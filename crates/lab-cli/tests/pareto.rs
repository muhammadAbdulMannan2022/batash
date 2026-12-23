use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};

fn pareto(runs: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_batash"))
        .arg("pareto")
        .arg(runs)
        .args(extra)
        .output()
        .unwrap()
}

fn row(image: &str, params: &str, score: f64, ssim: f64) -> Value {
    let reference = match params.split(':').next().unwrap() {
        "crop" => "same_crop",
        "resize" => "scaled_back",
        _ => "direct",
    };
    let status = match (ssim >= 0.9, score > 5.0) {
        (false, _) => "censored",
        (true, true) => "detected",
        (true, false) => "not_detected",
    };
    json!({
        "image_id": image, "input_sha256": format!("sha-{image}"), "params": params,
        "transform": params.split(':').next(), "seed": null, "status": status,
        "baseline_score_before": 100.0, "baseline_score_after": score,
        "psnr": 40.0, "ssim": ssim, "quality_reference": reference,
        "output_bytes": 50, "byte_delta": -150,
        "threshold": 5.0, "min_psnr": 30.0, "min_ssim": 0.9,
        "watermark_key": 42, "watermark_strength": 2.0, "tool_version": "0.1.0",
    })
}

fn write(path: &Path, rows: &[Value]) {
    let lines: Vec<String> = rows.iter().map(Value::to_string).collect();
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

/// Two photos, small enough to work out by hand.
fn example() -> Vec<Value> {
    vec![
        row("a", "jpeg:90", 80.0, 0.99), // medians 0.98, 70: on the frontier
        row("b", "jpeg:90", 60.0, 0.97),
        row("a", "jpeg:50", 40.0, 0.94), // medians 0.95, 30: on the frontier
        row("b", "jpeg:50", 20.0, 0.96),
        row("a", "blur:1", 50.0, 0.94), // medians 0.94, 45: beaten by jpeg:50
        row("b", "blur:1", 40.0, 0.94),
        row("a", "webp:30", 2.0, 0.91), // passes only on photo a: not ranked
        row("b", "webp:30", 1.0, 0.80),
        row("a", "crop:0.1", -3.0, 1.0), // best everywhere, but its own group
        row("b", "crop:0.1", 1.0, 1.0),
        row("a", "crop:0.2", -1.0, 1.0), // equal: below the threshold is chance
        row("b", "crop:0.2", 0.0, 1.0),
    ]
}

#[test]
fn matches_an_example_worked_out_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runs.jsonl");
    let mut rows = example();
    rows.swap(0, 2); // the summary must not depend on the order of the lines
    write(&path, &rows);
    let out = pareto(&path, &["--json"]);
    assert!(out.status.success(), "{out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["photos"], 2);

    // passed, hidden, censored, best_for, ranked, on_frontier
    let expected = [
        ("jpeg:90", 2, 0, 0, 0, true, true),
        ("jpeg:50", 2, 0, 0, 1, true, true),
        ("blur:1", 2, 0, 0, 0, true, false),
        ("webp:30", 1, 1, 1, 1, false, false),
        ("crop:0.1", 2, 2, 0, 2, true, true),
        ("crop:0.2", 2, 2, 0, 0, true, true),
    ];
    let steps = report["steps"].as_array().unwrap();
    assert_eq!(steps.len(), expected.len());
    for (s, (name, passed, hidden, censored, best_for, ranked, frontier)) in
        steps.iter().zip(expected)
    {
        assert_eq!(s["params"], name);
        assert_eq!(s["passed"], passed, "{s}");
        assert_eq!(s["hidden"], hidden, "{s}");
        assert_eq!(s["censored"], censored, "{s}");
        assert_eq!(s["best_for"], best_for, "{s}");
        assert_eq!(s["ranked"], ranked, "{s}");
        assert_eq!(s["on_frontier"], frontier, "{s}");
    }
    assert_eq!(steps[0]["median_score"], 70.0);
    assert_eq!(steps[0]["median_score_kept"], 0.7);
    assert_eq!(steps[0]["median_size_ratio"], 0.25);
    assert_eq!(steps[4]["median_score_kept"], 0.005); // -3 counts as 0
    assert!(pareto(&path, &[]).status.success());
}

#[test]
fn csv_keeps_every_value_and_quotes_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runs.jsonl");
    let mut rows = example();
    rows.push(row("odd, \"name\"", "jpeg:90", 0.1 + 0.2, 0.95));
    write(&path, &rows);
    let csv = dir.path().join("runs.csv");
    let csv_arg = ["--csv", csv.to_str().unwrap()];
    assert!(pareto(&path, &csv_arg).status.success());

    let text = fs::read_to_string(&csv).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), rows.len() + 1);
    let header: Vec<&str> = lines[0].split(',').collect();
    for field in [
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
    ] {
        assert!(header.contains(&field), "{field}");
    }
    assert!(
        lines[1..=12]
            .iter()
            .all(|l| l.split(',').count() == header.len())
    );
    let last = lines.last().unwrap();
    assert!(
        last.starts_with("\"odd, \"\"name\"\"\",jpeg,jpeg:90,"),
        "{last}"
    );
    assert!(last.contains(",0.30000000000000004,"), "{last}");

    assert!(
        !pareto(&path, &csv_arg).status.success(),
        "must not overwrite"
    );
}

#[test]
fn results_that_cannot_be_compared_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runs.jsonl");
    let error = |rows: &[Value]| {
        write(&path, rows);
        let out = pareto(&path, &["--json"]);
        let message = String::from_utf8_lossy(&out.stderr).into_owned();
        (!out.status.success()).then_some(message)
    };
    let base = row("a", "jpeg:90", 80.0, 0.99);

    let mut other = row("b", "jpeg:90", 80.0, 0.99);
    other["min_ssim"] = json!(0.8);
    assert!(
        error(&[base.clone(), other])
            .unwrap()
            .contains("different settings")
    );

    let changed = row("a", "jpeg:90", 70.0, 0.99);
    assert!(
        error(&[base.clone(), changed])
            .unwrap()
            .contains("line 2 repeats")
    );
    assert_eq!(error(&[base.clone(), base.clone()]), None);

    assert!(error(&[base, json!({"x": 1})]).unwrap().contains("line 2"));
    assert!(error(&[]).is_some());
}

#[test]
fn reads_what_sweep_writes() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("a.png");
    image::RgbImage::from_fn(160, 128, |x, y| {
        image::Rgb([x as u8, y as u8, (x * y / 90) as u8])
    })
    .save(&photo)
    .unwrap();
    let runs = dir.path().join("runs.jsonl");
    let sweep = Command::new(env!("CARGO_BIN_EXE_batash"))
        .args([
            "sweep".as_ref(),
            photo.as_os_str(),
            "--out".as_ref(),
            runs.as_os_str(),
        ])
        .output()
        .unwrap();
    assert!(sweep.status.success(), "{sweep:?}");
    let out = pareto(&runs, &[]);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("* ") && text.contains("jpeg:95") && text.contains("Crop"));
}
