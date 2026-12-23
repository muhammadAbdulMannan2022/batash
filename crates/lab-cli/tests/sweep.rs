use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

fn photos(dir: &Path) -> PathBuf {
    let photos = dir.join("photos");
    fs::create_dir(&photos).unwrap();
    for n in 1..=2_u32 {
        let pixel = |x, y| {
            [
                (x * n / 2) as u8,
                (y + 20 * n) as u8,
                (x * y / 64 % 256) as u8,
            ]
        };
        image::RgbImage::from_fn(160, 128, |x, y| image::Rgb(pixel(x, y)))
            .save(photos.join(format!("{n}.png")))
            .unwrap();
    }
    photos
}

fn sweep(photos: &Path, out: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_batash"))
        .arg("sweep")
        .arg(photos)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .unwrap()
}

fn rows(path: &Path) -> Vec<Value> {
    let text = fs::read_to_string(path).unwrap();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn config(dir: &Path, change: impl Fn(String) -> String) -> String {
    let default = concat!(env!("CARGO_MANIFEST_DIR"), "/default-sweep.toml");
    let text = fs::read_to_string(default).unwrap();
    let changed = change(text.clone());
    assert_ne!(changed, text, "the edit matched nothing");
    let path = dir.join("sweep.toml");
    fs::write(&path, changed).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn thread_count_does_not_change_the_results() {
    let dir = tempfile::tempdir().unwrap();
    let photos = photos(dir.path());
    let (one, many) = (dir.path().join("1.jsonl"), dir.path().join("8.jsonl"));
    let out = sweep(&photos, &one, &["--jobs", "1"]);
    assert!(out.status.success(), "{out:?}");
    assert!(sweep(&photos, &many, &["--jobs", "8"]).status.success());
    assert_eq!(fs::read(&one).unwrap(), fs::read(&many).unwrap());

    let again = sweep(&photos, &one, &[]);
    assert!(!again.status.success(), "results must not be overwritten");
}

#[test]
fn ladders_stop_at_the_first_breach_and_rows_are_complete() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("runs.jsonl");
    assert!(sweep(&photos(dir.path()), &out, &[]).status.success());

    let mut ended: HashMap<(String, String), bool> = HashMap::new();
    let mut seeds = Vec::new();
    for row in rows(&out) {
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
            assert!(row.get(field).is_some(), "{field} is missing: {row}");
        }
        let text = |f: &str| row[f].as_str().unwrap().to_owned();
        let ladder = ended
            .entry((text("image_id"), text("transform")))
            .or_default();
        assert!(!*ladder, "a step ran after a breach: {row}");

        let within =
            row["psnr"].as_f64().is_none_or(|v| v >= 30.0) && row["ssim"].as_f64().unwrap() >= 0.92;
        let found = row["baseline_score_after"].as_f64().unwrap() > 5.0;
        let expected = match (within, found) {
            (false, _) => "censored",
            (true, true) => "detected",
            (true, false) => "not_detected",
        };
        assert_eq!(row["status"], expected, "{row}");
        *ladder = !within;
        seeds.extend(row["seed"].as_u64());
    }
    assert_eq!(ended.len(), 2 * 7);
    assert!(
        ended.values().any(|stopped| *stopped),
        "no limit was ever reached"
    );
    let count = seeds.len();
    seeds.sort_unstable();
    seeds.dedup();
    assert_eq!(seeds.len(), count, "every random step needs its own seed");
}

#[test]
fn the_seed_setting_changes_only_random_steps() {
    let dir = tempfile::tempdir().unwrap();
    let photos = photos(dir.path());
    let config = config(dir.path(), |t| t.replace("seed = 1", "seed = 2"));
    let (a, b) = (dir.path().join("a.jsonl"), dir.path().join("b.jsonl"));
    assert!(sweep(&photos, &a, &[]).status.success());
    assert!(sweep(&photos, &b, &["--config", &config]).status.success());
    for (a, b) in rows(&a).iter().zip(rows(&b)) {
        if a["seed"].is_null() {
            assert_eq!(*a, b);
        } else if a["params"] == b["params"] {
            assert_ne!(a["output_sha256"], b["output_sha256"]);
        } else {
            break; // a different breach point shifts the remaining rows
        }
    }
}

#[test]
fn bad_settings_and_bad_images_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let photos = photos(dir.path());
    let out = dir.path().join("runs.jsonl");
    for (from, to) in [
        ("\"jpeg:95\", \"jpeg:90\"", "\"jpeg:90\", \"jpeg:95\""),
        ("\"jpeg:95\"", "\"webp:95\""),
        ("\"jpeg:95\"", "\"jpeg:0\""),
        ("min_ssim = 0.92", "min_sim = 0.92"),
        ("min_ssim = 0.92", "min_ssim = nan"),
    ] {
        let config = config(dir.path(), |t| t.replace(from, to));
        assert!(
            !sweep(&photos, &out, &["--config", &config])
                .status
                .success(),
            "{to}"
        );
        assert!(!out.exists(), "{to}");
    }

    fs::write(photos.join("0-broken.png"), b"not an image").unwrap();
    let result = sweep(&photos, &out, &[]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("1 of 3 images were skipped"));
    assert!(
        rows(&out).iter().any(|r| r["image_id"] == "2.png"),
        "good images still run"
    );
}
