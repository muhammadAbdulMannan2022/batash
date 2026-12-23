use std::{fs, path::Path, process::Command};

fn batash(args: &[&Path]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_batash"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn strip_then_inspect() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.png");
    let out_dir = dir.path().join("out");
    image::RgbaImage::from_fn(16, 9, |x, y| {
        image::Rgba([(x * 9) as u8, (y * 9) as u8, 0, 200])
    })
    .save(&source)
    .unwrap();
    let mut bytes = fs::read(&source).unwrap();
    bytes.extend(b"appended");
    fs::write(&source, &bytes).unwrap();

    let inspect = |path: &Path| -> serde_json::Value {
        let out = batash(&["inspect".as_ref(), "--json".as_ref(), path]);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let before = inspect(&source);
    assert_eq!(before["has_metadata"], true);
    assert_eq!(before["has_alpha"], true);
    assert_eq!(
        (&before["width"], &before["height"]),
        (&16.into(), &9.into())
    );

    let args: [&Path; 4] = ["strip".as_ref(), &source, "--out-dir".as_ref(), &out_dir];
    assert!(batash(&args).status.success());
    let after = inspect(&out_dir.join("in.clean.png"));
    assert_eq!(after["has_metadata"], false);
    assert_eq!(after["spectrum"], before["spectrum"]);

    assert_eq!(fs::read(&source).unwrap(), bytes, "the source was modified");
    assert!(
        !batash(&args).status.success(),
        "a second run must not overwrite"
    );
}

#[test]
fn unsupported_files_fail_with_a_message() {
    let out = batash(&[
        "inspect".as_ref(),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("Cargo.toml")
            .as_ref(),
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a JPEG, PNG or WebP"));
}

#[test]
fn compare_reports_scores_and_rejects_other_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let save = |name: &str, side, value| {
        let path = dir.path().join(name);
        image::GrayImage::from_pixel(side, side, image::Luma([value]))
            .save(&path)
            .unwrap();
        path
    };
    let (a, b, small) = (
        save("a.png", 32, 100),
        save("b.png", 32, 110),
        save("c.png", 16, 100),
    );

    let out = batash(&["compare".as_ref(), "--json".as_ref(), &a, &b]);
    assert!(out.status.success(), "{out:?}");
    let q: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!((q["psnr"].as_f64().unwrap() - 20.0 * 25.5_f64.log10()).abs() < 1e-9);
    assert_eq!(q["identical"], false);
    assert!(q["ms_ssim"].is_null());

    assert!(!batash(&["compare".as_ref(), &a, &small]).status.success());
}

#[test]
fn watermark_commands_work_together() {
    let dir = tempfile::tempdir().unwrap();
    let photos = dir.path().join("photos");
    fs::create_dir(&photos).unwrap();
    for n in 1..=4_u32 {
        image::RgbImage::from_fn(128, 128, |x, y| {
            image::Rgb([
                (x * n / 2) as u8,
                (y + 20 * n) as u8,
                (x * y / 64 % 256) as u8,
            ])
        })
        .save(photos.join(format!("{n}.png")))
        .unwrap();
    }

    let args: [&Path; 3] = ["calibrate".as_ref(), "--json".as_ref(), &photos];
    let out = batash(&args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        batash(&args).stdout,
        "calibration must be repeatable"
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["held_out"]["separated"], true, "{report}");
    assert_eq!(report["held_out"]["images"], 2);
    assert_eq!(report["held_out"]["null_trials"], 2000);

    let one = photos.join("1.png");
    assert!(!batash(&["calibrate".as_ref(), &one]).status.success());

    let key: [&Path; 2] = ["--key".as_ref(), "7".as_ref()];
    let embed: [&Path; 4] = ["embed".as_ref(), &one, "--out-dir".as_ref(), dir.path()];
    assert!(batash(&[&embed[..], &key].concat()).status.success());
    let detect = |path: &Path| {
        let out = batash(&[&["detect".as_ref(), path], &key[..]].concat());
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(detect(&dir.path().join("1.marked.png")).contains(": DETECTED"));
    assert!(detect(&one).contains("not detected"));
}

#[test]
fn transform_writes_the_right_file_type() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.png");
    image::RgbImage::from_fn(64, 48, |x, y| {
        image::Rgb([(x * 4) as u8, (y * 5) as u8, 90])
    })
    .save(&source)
    .unwrap();
    let run = |args: &[&str]| {
        let mut all: Vec<&Path> = vec!["transform".as_ref(), &source];
        all.extend(["--out-dir".as_ref(), dir.path()]);
        all.extend(args.iter().map(Path::new));
        batash(&all).status.success()
    };

    assert!(run(&["--apply", "jpeg:80"]));
    assert!(
        fs::read(dir.path().join("in.jpeg-80.jpg"))
            .unwrap()
            .starts_with(&[0xff, 0xd8])
    );
    assert!(run(&["--apply", "rgb-jitter:3", "--seed", "5"]));
    assert!(dir.path().join("in.rgb-jitter-3-seed-5.png").exists());

    assert!(!run(&["--apply", "rgb-jitter:3"]), "a seed is required");
    assert!(!run(&["--apply", "jpeg:0"]));
}
