use std::{
    fs::{self, File},
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use batash_metrics::{Plane, compare, sha256_hex};
use batash_transforms::{QualityReference, Transform, strip_bytes};
use batash_watermark::Detector;
use image::{DynamicImage, ImageFormat};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{files, gate::Gate, watermark::check_strength};

const DEFAULT_CONFIG: &str = include_str!("../default-sweep.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    seed: u64,
    key: u64,
    strength: f64,
    threshold: f64,
    min_psnr: f64,
    min_ssim: f64,
    upload_jpeg_quality: u8,
    ladders: Vec<Vec<Transform>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Within the quality limits, and the watermark was still found.
    Detected,
    /// Within the quality limits, and the watermark was not found.
    NotDetected,
    /// Below a quality limit. The ladder stopped here.
    Censored,
    /// The change could not be applied. The ladder stopped here.
    Failed,
}

/// One line of the results file.
#[derive(Serialize)]
struct Row {
    image_id: String,
    input_sha256: String,
    /// Metadata was removed, and the removal verified, before anything else.
    meta_stripped: bool,
    transform: &'static str,
    /// The transform and its strength, such as `jpeg:75`.
    params: String,
    /// `None` for transforms without randomness.
    seed: Option<u64>,
    status: Status,
    error: Option<String>,
    baseline_score_before: f64,
    #[serde(flatten)]
    outcome: Option<Outcome>,
    threshold: f64,
    min_psnr: f64,
    min_ssim: f64,
    watermark_key: u64,
    watermark_strength: f64,
    tool_version: &'static str,
}

/// Measurements against the marked image before the change.
#[derive(Serialize)]
struct Outcome {
    baseline_score_after: f64,
    /// Score after also re-encoding the result as an upload would.
    score_after_upload: f64,
    /// `None` when no pixel differs.
    psnr: Option<f64>,
    ssim: Option<f64>,
    ms_ssim: Option<f64>,
    hf_energy_delta: f64,
    quality_reference: QualityReference,
    output_sha256: String,
    /// The output file differs from the marked image saved as PNG.
    sha256_changed: bool,
    output_bytes: usize,
    /// Output size minus the size of the marked image saved as PNG.
    byte_delta: i64,
}

/// A marked image and everything about it that its ladders share.
struct Subject {
    image_id: String,
    input_sha256: String,
    marked: DynamicImage,
    marked_sha256: String,
    marked_bytes: usize,
    score: f64,
}

pub fn run(
    paths: &[PathBuf],
    config: Option<&Path>,
    out: &Path,
    jobs: usize,
    gate: &Gate,
) -> Result<()> {
    let config = load_config(config)?;
    let paths = files::expand(paths)?;
    ensure!(!paths.is_empty(), "no images found");
    let pool = rayon::ThreadPoolBuilder::new().num_threads(jobs).build()?;

    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file =
        File::create_new(out).with_context(|| format!("cannot create {}", out.display()))?;

    // Images go one at a time to limit memory; an image's ladders run in
    // parallel. Rows are written in a fixed order, whatever finishes first.
    let mut tally = Tally::new(&config);
    let mut skipped = 0;
    for (i, path) in paths.iter().enumerate() {
        eprintln!("[{}/{}] {}", i + 1, paths.len(), path.display());
        let subject = match prepare(path, &config, gate) {
            Ok(subject) => subject,
            Err(error) => {
                eprintln!("  skipped: {error:#}");
                skipped += 1;
                continue;
            }
        };
        let ladders: Vec<Vec<Row>> = pool.install(|| {
            config
                .ladders
                .par_iter()
                .map(|ladder| climb(&subject, ladder, &config))
                .collect::<Result<_>>()
        })?;
        for row in ladders.iter().flatten() {
            serde_json::to_writer(&mut file, row)?;
            file.write_all(b"\n")?;
            tally.add(row);
        }
    }

    tally.print();
    println!("\nresults: {}", out.display());
    if skipped > 0 {
        bail!("{skipped} of {} images were skipped", paths.len());
    }
    Ok(())
}

fn load_config(path: Option<&Path>) -> Result<Config> {
    let text = match path {
        Some(path) => {
            fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?
        }
        None => DEFAULT_CONFIG.to_owned(),
    };
    let config: Config = toml::from_str(&text).context("invalid sweep settings")?;
    check_strength(config.strength)?;
    ensure!(config.threshold.is_finite(), "threshold must be a number");
    ensure!(
        config.min_psnr.is_finite() && config.min_ssim.is_finite(),
        "quality limits must be numbers"
    );
    ensure!(
        (1..=100).contains(&config.upload_jpeg_quality),
        "upload_jpeg_quality must be 1 to 100"
    );
    ensure!(!config.ladders.is_empty(), "there are no ladders");
    for ladder in &config.ladders {
        ensure!(!ladder.is_empty(), "a ladder is empty");
        for pair in ladder.windows(2) {
            ensure!(
                pair[0].name() == pair[1].name() && pair[0].severity() < pair[1].severity(),
                "a ladder must hold one kind of change, weakest first: {} then {}",
                pair[0],
                pair[1]
            );
        }
    }
    Ok(config)
}

/// Strips metadata, embeds the watermark and checks that it can be found.
fn prepare(path: &Path, config: &Config, gate: &Gate) -> Result<Subject> {
    let source = gate.read(path)?;
    let clean = strip_bytes(&source)?.bytes;
    let marked = batash_watermark::embed(
        &batash_transforms::decode(&clean)?,
        config.key,
        config.strength,
    );
    let score = Detector::new(&Plane::luma(&marked)).score(config.key);
    ensure!(
        score > config.threshold,
        "the watermark cannot be found even before any change (score {score:.2})"
    );
    let png = png(&marked)?;
    Ok(Subject {
        image_id: path
            .file_name()
            .context("not a file name")?
            .to_string_lossy()
            .into_owned(),
        input_sha256: sha256_hex(&source),
        marked_sha256: sha256_hex(&png),
        marked_bytes: png.len(),
        marked,
        score,
    })
}

/// Applies a ladder's steps in order and stops after the first that fails or
/// breaks a quality limit. That step is still recorded.
fn climb(subject: &Subject, ladder: &[Transform], config: &Config) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for transform in ladder {
        let seed = transform
            .is_random()
            .then(|| derive_seed(config.seed, &subject.input_sha256, *transform));
        let (status, outcome, error) = match measure(subject, *transform, seed, config) {
            Ok(outcome) => (judge(&outcome, config), Some(outcome), None),
            Err(error) => (Status::Failed, None, Some(format!("{error:#}"))),
        };
        rows.push(Row {
            image_id: subject.image_id.clone(),
            input_sha256: subject.input_sha256.clone(),
            meta_stripped: true,
            transform: transform.name(),
            params: transform.to_string(),
            seed,
            status,
            error,
            baseline_score_before: subject.score,
            outcome,
            threshold: config.threshold,
            min_psnr: config.min_psnr,
            min_ssim: config.min_ssim,
            watermark_key: config.key,
            watermark_strength: config.strength,
            tool_version: env!("CARGO_PKG_VERSION"),
        });
        if matches!(status, Status::Censored | Status::Failed) {
            break;
        }
    }
    Ok(rows)
}

fn judge(outcome: &Outcome, config: &Config) -> Status {
    // A missing PSNR means identical pixels. A missing SSIM means the image is
    // too small to judge, which must not count as a pass.
    let psnr_ok = outcome.psnr.is_none_or(|v| v >= config.min_psnr);
    let ssim_ok = outcome.ssim.is_some_and(|v| v >= config.min_ssim);
    if !(psnr_ok && ssim_ok) {
        Status::Censored
    } else if outcome.baseline_score_after > config.threshold {
        Status::Detected
    } else {
        Status::NotDetected
    }
}

fn measure(
    subject: &Subject,
    transform: Transform,
    seed: Option<u64>,
    config: &Config,
) -> Result<Outcome> {
    let changed = transform.apply(&subject.marked, seed)?;
    let (reference, aligned) = transform.align(&subject.marked, &changed.image);
    let quality = compare(&reference, &aligned)?;

    let score = |image: &DynamicImage| Detector::new(&Plane::luma(image)).score(config.key);
    let upload = Transform::Jpeg(config.upload_jpeg_quality).apply(&changed.image, None)?;
    let bytes = match changed.encoded {
        Some(bytes) => bytes,
        None => png(&changed.image)?,
    };
    let output_sha256 = sha256_hex(&bytes);
    Ok(Outcome {
        baseline_score_after: score(&changed.image),
        score_after_upload: score(&upload.image),
        psnr: (!quality.identical).then_some(quality.psnr),
        ssim: quality.ssim,
        ms_ssim: quality.ms_ssim,
        hf_energy_delta: quality.hf_energy_delta,
        quality_reference: transform.quality_reference(),
        sha256_changed: output_sha256 != subject.marked_sha256,
        output_sha256,
        output_bytes: bytes.len(),
        byte_delta: bytes.len() as i64 - subject.marked_bytes as i64,
    })
}

/// A seed that depends only on the experiment, never on thread timing. It is
/// kept to 53 bits so that every JSON reader can hold it exactly.
fn derive_seed(master: u64, input_sha256: &str, transform: Transform) -> u64 {
    let digest = sha256_hex(format!("{master}|{input_sha256}|{transform}").as_bytes());
    u64::from_str_radix(&digest[..16], 16).expect("a SHA-256 is hexadecimal") >> 11
}

fn png(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// How many images ended up with each status, per step.
struct Tally(Vec<(String, [usize; 4])>);

impl Tally {
    fn new(config: &Config) -> Self {
        let steps = config.ladders.iter().flatten();
        Self(steps.map(|t| (t.to_string(), [0; 4])).collect())
    }

    fn add(&mut self, row: &Row) {
        if let Some((_, counts)) = self.0.iter_mut().find(|(name, _)| *name == row.params) {
            counts[row.status as usize] += 1;
        }
    }

    fn print(&self) {
        println!("\nchange             detected  not detected  censored  failed");
        for (name, [detected, not_detected, censored, failed]) in &self.0 {
            println!("{name:<18} {detected:>8}  {not_detected:>12}  {censored:>8}  {failed:>6}");
        }
        println!("\ncensored = broke a quality limit, so stronger steps were not tried");
    }
}
