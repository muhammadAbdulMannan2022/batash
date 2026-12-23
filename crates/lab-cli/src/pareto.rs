use std::{collections::HashMap, fs, path::Path};

use anyhow::{Context, Result, ensure};
use batash_transforms::{QualityReference, Transform};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sweep::Status;

/// CSV columns, in order. The names are those of the results file.
const COLUMNS: [&str; 30] = [
    "image_id",
    "transform",
    "params",
    "sha256_changed",
    "meta_stripped",
    "baseline_score_before",
    "baseline_score_after",
    "psnr",
    "ssim",
    "hf_energy_delta",
    "byte_delta",
    "status",
    "score_after_upload",
    "ms_ssim",
    "quality_reference",
    "output_bytes",
    "seed",
    "error",
    "threshold",
    "min_psnr",
    "min_ssim",
    "watermark_key",
    "watermark_strength",
    "input_sha256",
    "output_sha256",
    "tool_version",
    // Derived, for plotting without further work.
    "score_kept",
    "size_ratio",
    "ranked",
    "on_frontier",
];

/// Settings that must match for results to be comparable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Settings {
    threshold: f64,
    min_psnr: f64,
    min_ssim: f64,
    watermark_key: u64,
    watermark_strength: f64,
    tool_version: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Run {
    image_id: String,
    input_sha256: String,
    params: String,
    seed: Option<u64>,
    status: Status,
    baseline_score_before: f64,
    #[serde(flatten)]
    settings: Settings,
    // Missing when the change failed.
    baseline_score_after: Option<f64>,
    psnr: Option<f64>,
    ssim: Option<f64>,
    quality_reference: Option<QualityReference>,
    output_bytes: Option<i64>,
    byte_delta: Option<i64>,
}

impl Run {
    fn photo(&self) -> (&str, &str) {
        (&self.image_id, &self.input_sha256)
    }

    fn passed(&self) -> bool {
        matches!(self.status, Status::Detected | Status::NotDetected)
    }

    /// Share of the original score that is left. Chance can push a score below
    /// zero, which means no more than zero does.
    fn score_kept(&self) -> Option<f64> {
        Some(self.baseline_score_after?.max(0.0) / self.baseline_score_before)
    }

    /// Output size relative to the marked image saved as PNG.
    fn size_ratio(&self) -> Option<f64> {
        let bytes = self.output_bytes?;
        Some(bytes as f64 / (bytes - self.byte_delta?) as f64)
    }
}

/// One step, such as `jpeg:75`, over all photos.
///
/// The medians cover only the photos on which the step passed the limits.
#[derive(Debug, Serialize)]
struct Step {
    params: String,
    quality_reference: Option<QualityReference>,
    passed: usize,
    /// Passed, and the watermark was not found.
    hidden: usize,
    censored: usize,
    failed: usize,
    /// Photos for which this step left the lowest score within the limits,
    /// among steps whose quality is measured in the same way.
    best_for: usize,
    median_score: Option<f64>,
    median_score_kept: Option<f64>,
    /// `None` in JSON also when the median image is identical.
    median_psnr: Option<f64>,
    median_ssim: Option<f64>,
    median_size_ratio: Option<f64>,
    /// Passed on every photo, so its medians can be compared fairly.
    ranked: bool,
    /// No other ranked step has both better SSIM and a lower score.
    on_frontier: bool,
}

#[derive(Serialize)]
struct Report {
    photos: usize,
    settings: Settings,
    steps: Vec<Step>,
}

pub fn run(path: &Path, csv: Option<&Path>, json: bool) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let (runs, values) = parse(&text).with_context(|| format!("in {}", path.display()))?;
    let report = summarise(&runs);

    if let Some(csv) = csv {
        batash_transforms::write_new(csv, to_csv(&runs, &values, &report.steps).as_bytes())
            .with_context(|| format!("cannot write {}", csv.display()))?;
        eprintln!("saved {} results to {}", runs.len(), csv.display());
    }
    if json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        print_text(&report);
    }
    Ok(())
}

/// Reads results and refuses mixtures that cannot be compared.
fn parse(text: &str) -> Result<(Vec<Run>, Vec<Value>)> {
    let mut runs: Vec<Run> = Vec::new();
    let mut values = Vec::new();
    let mut seen: HashMap<(String, String, String), usize> = HashMap::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let context = || format!("line {} is not a sweep result", i + 1);
        let value: Value = serde_json::from_str(line).with_context(context)?;
        let run = Run::deserialize(&value).with_context(context)?;
        ensure!(
            !run.passed()
                || run.baseline_score_after.is_some()
                    && run.ssim.is_some()
                    && run.quality_reference.is_some(),
            "line {} passed the limits but lacks measurements",
            i + 1
        );
        if let Some(first) = runs.first() {
            ensure!(
                first.settings == run.settings,
                "line {} used different settings from the first line; summarise each sweep separately",
                i + 1
            );
        }
        let key = (
            run.image_id.clone(),
            run.input_sha256.clone(),
            run.params.clone(),
        );
        if let Some(earlier) = seen.get(&key) {
            ensure!(
                runs[*earlier] == run,
                "line {} repeats {} for {} with a different result",
                i + 1,
                run.params,
                run.image_id
            );
            continue; // the same photo was listed twice
        }
        seen.insert(key, runs.len());
        runs.push(run);
        values.push(value);
    }
    ensure!(!runs.is_empty(), "there are no results");
    Ok((runs, values))
}

fn summarise(runs: &[Run]) -> Report {
    let mut photos: Vec<_> = runs.iter().map(Run::photo).collect();
    photos.sort_unstable();
    photos.dedup();

    let mut names: Vec<&str> = Vec::new();
    let mut kinds: Vec<&str> = Vec::new();
    for run in runs {
        if !names.contains(&run.params.as_str()) {
            names.push(&run.params);
        }
        if !kinds.contains(&kind(&run.params)) {
            kinds.push(kind(&run.params));
        }
    }
    // Some photos reach strong steps that earlier ones did not, so restore each ladder's order.
    let severity = |name: &str| name.parse().map_or(0.0, Transform::severity);
    names.sort_by(|a, b| {
        let place = |name| kinds.iter().position(|k| *k == kind(name));
        place(a)
            .cmp(&place(b))
            .then(severity(a).total_cmp(&severity(b)))
    });

    let winners = winners(runs);
    let mut steps: Vec<Step> = names
        .into_iter()
        .map(|name| {
            let all: Vec<&Run> = runs.iter().filter(|r| r.params == name).collect();
            let passed: Vec<&Run> = all.iter().copied().filter(|r| r.passed()).collect();
            let count = |status| all.iter().filter(|r| r.status == status).count();
            let median_of = |f: &dyn Fn(&Run) -> Option<f64>| {
                median(passed.iter().filter_map(|r| f(r)).collect())
            };
            Step {
                params: name.to_owned(),
                quality_reference: all.iter().find_map(|r| r.quality_reference),
                passed: passed.len(),
                hidden: count(Status::NotDetected),
                censored: count(Status::Censored),
                failed: count(Status::Failed),
                best_for: winners.iter().filter(|w| **w == name).count(),
                median_score: median_of(&|r| r.baseline_score_after),
                median_score_kept: median_of(&Run::score_kept),
                median_psnr: median_of(&|r| Some(r.psnr.unwrap_or(f64::INFINITY))),
                median_ssim: median_of(&|r| r.ssim),
                median_size_ratio: median_of(&Run::size_ratio),
                ranked: passed.len() == photos.len(),
                on_frontier: false,
            }
        })
        .collect();

    let threshold = runs[0].settings.threshold;
    let frontier: Vec<bool> = steps
        .iter()
        .map(|a| a.ranked && !steps.iter().any(|b| b.ranked && dominates(b, a, threshold)))
        .collect();
    for (step, on_frontier) in steps.iter_mut().zip(frontier) {
        step.on_frontier = on_frontier;
    }
    Report {
        photos: photos.len(),
        settings: runs[0].settings.clone(),
        steps,
    }
}

/// The part of a step's name before the colon.
fn kind(params: &str) -> &str {
    params.split(':').next().unwrap_or(params)
}

/// Whether `b` is at least as good as `a` in both respects and better in one.
/// Scores at or below the threshold count as equal: differences there are chance.
fn dominates(b: &Step, a: &Step, threshold: f64) -> bool {
    if a.quality_reference != b.quality_reference {
        return false;
    }
    let point = |s: &Step| Some((s.median_ssim?, s.median_score?.max(threshold)));
    let (Some((ssim_a, score_a)), Some((ssim_b, score_b))) = (point(a), point(b)) else {
        return false;
    };
    ssim_b >= ssim_a && score_b <= score_a && (ssim_b > ssim_a || score_b < score_a)
}

/// The step with the lowest passing score, for each photo and way of measuring
/// quality. When the watermark is hidden by several, the best SSIM wins, and
/// after that the step that was tried first.
fn winners(runs: &[Run]) -> Vec<&str> {
    let mut best: Vec<&Run> = Vec::new();
    for run in runs.iter().filter(|r| r.passed()) {
        let rank = |r: &Run| {
            let score = r.baseline_score_after.unwrap_or(f64::INFINITY);
            (score.max(r.settings.threshold), -r.ssim.unwrap_or(0.0))
        };
        let same = |b: &&mut &Run| {
            b.photo() == run.photo() && b.quality_reference == run.quality_reference
        };
        match best.iter_mut().find(same) {
            Some(current) if rank(run) < rank(current) => *current = run,
            Some(_) => {}
            None => best.push(run),
        }
    }
    best.into_iter().map(|r| r.params.as_str()).collect()
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    let upper = *values.get(middle)?;
    Some(if values.len() % 2 == 1 {
        upper
    } else {
        (values[middle - 1] + upper) / 2.0
    })
}

fn to_csv(runs: &[Run], values: &[Value], steps: &[Step]) -> String {
    let mut out = COLUMNS.join(",") + "\n";
    for (run, value) in runs.iter().zip(values) {
        let step = steps.iter().find(|s| s.params == run.params);
        let cells = COLUMNS.map(|column| {
            let derived = match column {
                "score_kept" => run.score_kept().into(),
                "size_ratio" => run.size_ratio().into(),
                "ranked" => step.map(|s| s.ranked).into(),
                "on_frontier" => step.map(|s| s.on_frontier).into(),
                _ => value.get(column).cloned().unwrap_or(Value::Null),
            };
            match derived {
                Value::Null => String::new(),
                Value::String(text) => quote(&text),
                other => other.to_string(),
            }
        });
        out += &(cells.join(",") + "\n");
    }
    out
}

fn quote(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

fn print_text(r: &Report) {
    let groups = [
        (
            QualityReference::Direct,
            "Noise, blur and compression",
            "compared pixel by pixel",
        ),
        (
            QualityReference::ScaledBack,
            "Resize",
            "compared after scaling back",
        ),
        (
            QualityReference::SameCrop,
            "Crop",
            "SSIM ignores the part that was cut away",
        ),
    ];
    println!(
        "{} photos; limits: PSNR {} dB, SSIM {}; detected above {}",
        r.photos, r.settings.min_psnr, r.settings.min_ssim, r.settings.threshold
    );
    for (reference, title, note) in groups {
        let steps: Vec<&Step> = r
            .steps
            .iter()
            .filter(|s| s.quality_reference == Some(reference))
            .collect();
        if steps.is_empty() {
            continue;
        }
        println!("\n{title} ({note})");
        println!(
            "  change            passed  hidden  best for    score  kept     ssim     psnr   size"
        );
        for s in steps {
            print_step(s);
        }
    }
    let failed: usize = r.steps.iter().map(|s| s.failed).sum();
    if failed > 0 {
        println!("\n{failed} results failed; see the error field in the results file");
    }
    println!(
        "\n* best trade-off: no other fully passing change in its group has both better\n  \
           SSIM and a lower score. Changes that broke a limit on any photo are not ranked,\n  \
           because their medians cover only the easier photos.\n\
         best for = photos where this change left the lowest score within the limits\n\
         score, kept, ssim, psnr, size = medians over the photos that passed"
    );
}

fn print_step(s: &Step) {
    let number = |v: Option<f64>, digits: usize| match v {
        Some(v) if v.is_infinite() => "same".to_owned(),
        Some(v) => format!("{v:.digits$}"),
        None => "-".to_owned(),
    };
    let percent = |v: Option<f64>| v.map_or("-".to_owned(), |v| format!("{:.0}%", v * 100.0));
    println!(
        "{} {:<17} {:>6} {:>7} {:>9} {:>8} {:>5} {:>8} {:>8} {:>6}",
        if s.on_frontier { "*" } else { " " },
        s.params,
        s.passed,
        s.hidden,
        s.best_for,
        number(s.median_score, 1),
        percent(s.median_score_kept),
        number(s.median_ssim, 4),
        number(s.median_psnr, 2),
        percent(s.median_size_ratio),
    );
}
