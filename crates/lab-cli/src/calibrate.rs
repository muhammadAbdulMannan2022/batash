use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use batash_metrics::{Plane, compare};
use batash_watermark::Detector;
use rayon::prelude::*;
use serde::Serialize;

use crate::{files, gate::Gate, watermark::check_strength};

pub struct Settings {
    pub key: u64,
    pub strength: f64,
    pub null_keys: u64,
    pub false_positive_rate: f64,
}

#[derive(Serialize)]
struct Report {
    key: u64,
    strength: f64,
    target_false_positive_rate: f64,
    /// Chosen using only the images that are not held out.
    threshold: f64,
    held_out: HeldOut,
    images: Vec<ImageScores>,
}

/// Results on images that played no part in choosing the threshold.
#[derive(Serialize)]
struct HeldOut {
    images: usize,
    detected: usize,
    false_positives: usize,
    null_trials: usize,
    /// Every marked image is above the threshold and every clean one below it.
    separated: bool,
}

#[derive(Serialize)]
struct ImageScores {
    path: String,
    held_out: bool,
    clean_score: f64,
    marked_score: f64,
    psnr: f64,
    ssim: Option<f64>,
    /// Highest score that a key which was not embedded reached.
    null_max: f64,
    #[serde(skip)]
    null: Vec<f64>,
}

pub fn run(paths: &[PathBuf], settings: &Settings, json: bool, gate: &Gate) -> Result<()> {
    check_strength(settings.strength)?;
    let rate = settings.false_positive_rate;
    ensure!(rate > 0.0 && rate < 1.0, "--fpr must be between 0 and 1");
    let paths = files::expand(paths)?;
    ensure!(
        paths.len() >= 2,
        "calibration needs at least two images: one to set the threshold and one to test it"
    );

    // Images are handled one by one to limit memory; keys are scored in parallel.
    let images = paths
        .iter()
        .enumerate()
        .map(|(i, path)| measure(path, i % 2 == 1, settings, gate))
        .collect::<Result<Vec<_>>>()?;

    let mut fit: Vec<f64> = nulls(&images, false).collect();
    let allowed = (fit.len() as f64 * rate) as usize;
    ensure!(
        allowed >= 1,
        "{} trials cannot support a false-positive rate of {rate}; raise --null-keys or --fpr",
        fit.len()
    );
    fit.sort_by(|a, b| b.total_cmp(a));
    let threshold = fit[allowed];

    let test = || images.iter().filter(|i| i.held_out);
    let detected = test().filter(|i| i.marked_score > threshold).count();
    let held_out = HeldOut {
        images: test().count(),
        detected,
        false_positives: nulls(&images, true).filter(|s| *s > threshold).count(),
        null_trials: nulls(&images, true).count(),
        separated: detected == test().count() && test().all(|i| i.clean_score <= threshold),
    };
    let report = Report {
        key: settings.key,
        strength: settings.strength,
        target_false_positive_rate: rate,
        threshold,
        held_out,
        images,
    };
    if json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        print_text(&report);
    }
    Ok(())
}

fn nulls(images: &[ImageScores], held_out: bool) -> impl Iterator<Item = f64> {
    images
        .iter()
        .filter(move |i| i.held_out == held_out)
        .flat_map(|i| i.null.iter().copied())
}

fn measure(path: &Path, held_out: bool, settings: &Settings, gate: &Gate) -> Result<ImageScores> {
    let image = gate.open(path)?;
    let marked = batash_watermark::embed(&image, settings.key, settings.strength);
    let quality = compare(&image, &marked)?;
    let clean = Detector::new(&Plane::luma(&image));
    let null: Vec<f64> = (1..=settings.null_keys)
        .into_par_iter()
        .map(|offset| clean.score(settings.key.wrapping_add(offset)))
        .collect();
    Ok(ImageScores {
        path: path.display().to_string(),
        held_out,
        clean_score: clean.score(settings.key),
        marked_score: Detector::new(&Plane::luma(&marked)).score(settings.key),
        psnr: quality.psnr,
        ssim: quality.ssim,
        null_max: null.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        null,
    })
}

fn print_text(r: &Report) {
    println!("   clean   marked  null max     psnr    ssim  image (* = held out)");
    for i in &r.images {
        println!(
            "{:>8.2} {:>8.2}  {:>8.2}  {:>7.2}  {}  {}{}",
            i.clean_score,
            i.marked_score,
            i.null_max,
            i.psnr,
            i.ssim.map_or("   n/a".into(), |s| format!("{s:.4}")),
            i.path,
            if i.held_out { " *" } else { "" }
        );
    }
    let h = &r.held_out;
    println!("\nthreshold        {:.3}", r.threshold);
    println!(
        "held-out images  {} of {} marked detected",
        h.detected, h.images
    );
    println!(
        "false positives  {} of {} ({:.4}%, target {:.4}%)",
        h.false_positives,
        h.null_trials,
        100.0 * h.false_positives as f64 / h.null_trials as f64,
        100.0 * r.target_false_positive_rate
    );
    println!(
        "verdict          {}",
        if h.separated {
            "separated"
        } else {
            "NOT separated: do not use this setup for sweeps"
        }
    );
}
