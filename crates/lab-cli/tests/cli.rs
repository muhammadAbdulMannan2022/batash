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
