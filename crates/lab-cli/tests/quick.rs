use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn batash(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_batash"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = batash(dir, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// A folder with two pictures, each with data appended as "metadata".
fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.png", "b.png"] {
        let path = dir.path().join(name);
        image::RgbImage::from_fn(160, 128, |x, y| {
            image::Rgb([x as u8, y as u8, (x * y / 90) as u8])
        })
        .save(&path)
        .unwrap();
        let mut bytes = fs::read(&path).unwrap();
        bytes.extend(b"secret");
        fs::write(&path, bytes).unwrap();
    }
    dir
}

fn pixels(path: &Path) -> image::DynamicImage {
    image::open(path).unwrap()
}

#[test]
fn detect_and_remove_in_one_line() {
    let dir = folder();
    let (dir, source) = (dir.path(), dir.path().join("a.png"));
    let before = fs::read(&source).unwrap();
    let text = ok(dir, &["-d", "-rm", "-in", "a.png", "-out", "clean.png"]);
    assert!(
        text.contains("trailing data") && text.contains("saved clean.png"),
        "{text}"
    );
    assert!(!text.contains('\x1b'), "no colour codes outside a terminal");
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(pixels(&dir.join("clean.png")), pixels(&source));
    assert!(ok(dir, &["clean.png"]).contains("no metadata found"));

    let again = batash(dir, &["-rm", "-in", "a.png", "-out", "clean.png"]);
    assert!(!again.status.success(), "must not overwrite");
    assert!(
        !batash(dir, &["-rm", "-in", "a.png", "-out", "a.png"])
            .status
            .success()
    );
    assert_eq!(fs::read(&source).unwrap(), before);
}

#[test]
fn names_are_chosen_when_out_is_left_out() {
    let dir = folder();
    let dir = dir.path();
    ok(dir, &["-rm", "a.png"]);
    assert!(dir.join("a.clean.png").exists());
    ok(dir, &["-t", "jpeg:80", "a.png"]);
    assert!(
        fs::read(dir.join("a.new.jpg"))
            .unwrap()
            .starts_with(&[0xff, 0xd8])
    );
}

#[test]
fn folders_are_processed_whole() {
    let dir = folder();
    let dir = dir.path();
    fs::write(dir.join("broken.png"), b"not a picture").unwrap();
    let out = batash(dir, &["-rm", "-in", ".", "-out", "clean"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("1 of 3 pictures failed"));
    assert!(dir.join("clean/a.png").exists() && dir.join("clean/b.png").exists());
}

#[test]
fn mark_attack_and_find_in_one_line() {
    let dir = folder();
    let dir = dir.path();
    let text = ok(
        dir,
        &["-mark", "42", "-t", "jpeg:80", "-find", "42", "a.png"],
    );
    assert!(text.contains("FOUND") && text.contains("PSNR"), "{text}");
    assert!(ok(dir, &["-find", "43", "a.new.jpg"]).contains("not found"));
    let text = ok(
        dir,
        &["-mark", "42", "-t", "crop:0.1", "-find", "42", "b.png"],
    );
    assert!(text.contains("not found"), "{text}");
}

#[test]
fn the_output_name_decides_the_format() {
    let dir = folder();
    let dir = dir.path();
    let text = ok(dir, &["-in", "a.png", "-out", "a.webp", "-q", "70"]);
    assert!(text.contains("webp:70"), "{text}");
    assert_eq!(&fs::read(dir.join("a.webp")).unwrap()[8..12], b"WEBP");
    for bad in [
        &["-in", "a.png", "-out", "a.gif"][..],
        &["-in", "a.png", "-out", "z.png"],
    ] {
        assert!(!batash(dir, bad).status.success(), "{bad:?}");
    }
}

#[test]
fn rotation_from_exif_is_kept_when_pixels_are_rewritten() {
    let dir = folder();
    let dir = dir.path();
    let png = fs::read(dir.join("a.png")).unwrap();
    // An eXIf chunk right after the header, asking for a quarter turn.
    let mut body = b"eXIfII*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    let crc = !body.iter().fold(!0_u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| {
            (c >> 1) ^ (0xedb8_8320 * (c & 1))
        })
    });
    let mut turned = png[..33].to_vec();
    turned.extend((body.len() as u32 - 4).to_be_bytes());
    turned.append(&mut body);
    turned.extend(crc.to_be_bytes());
    turned.extend(&png[33..]);
    fs::write(dir.join("turned.png"), turned).unwrap();

    ok(dir, &["-in", "turned.png", "-out", "turned.jpg"]);
    let out = pixels(&dir.join("turned.jpg"));
    assert_eq!((out.width(), out.height()), (128, 160));
}

#[test]
fn help_json_and_mistakes() {
    let dir = folder();
    let dir = dir.path();
    assert!(ok(dir, &[]).contains("Quick use"));
    assert!(ok(dir, &["--help"]).contains("sweep"));
    let report: serde_json::Value =
        serde_json::from_str(&ok(dir, &["-d", "-json", "a.png"])).unwrap();
    assert_eq!(report["origin"]["ai_generated"], false);
    for bad in [
        &["-d"][..],
        &["-d", "missing.png"],
        &["-rm", "-json", "a.png"],
        &["nonsense"],
    ] {
        assert!(!batash(dir, bad).status.success(), "{bad:?}");
    }
}
