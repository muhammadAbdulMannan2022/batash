use std::{
    fs,
    path::Path,
    process::{Command, Output},
    time::{Duration, Instant},
};

fn batash(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_batash"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let body = [name.as_slice(), data].concat();
    let crc = !body.iter().fold(!0_u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| {
            (c >> 1) ^ (0xedb8_8320 * (c & 1))
        })
    });
    let length = u32::try_from(data.len()).unwrap().to_be_bytes();
    [&length[..], &body, &crc.to_be_bytes()].concat()
}

/// A few dozen bytes that claim to be a 60,000 x 60,000 pixel picture.
fn bomb() -> Vec<u8> {
    let side = 60_000_u32.to_be_bytes();
    let header = [&side[..], &side, &[8, 2, 0, 0, 0]].concat();
    [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &header),
        chunk(b"IDAT", &[0x78, 0x9c, 3, 0, 0, 0, 0, 1]),
        chunk(b"IEND", &[]),
    ]
    .concat()
}

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    image::RgbImage::from_fn(200, 100, |x, y| image::Rgb([x as u8, y as u8, 9]))
        .save(dir.path().join("ok.png"))
        .unwrap();
    dir
}

fn stopped(out: &Output, reason: &str) {
    let message = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{out:?}");
    assert!(
        message.contains(reason) && message.contains("-force"),
        "{message}"
    );
}

#[test]
fn every_command_stops_at_a_decompression_bomb() {
    let dir = folder();
    let dir = dir.path();
    fs::write(dir.join("bomb.png"), bomb()).unwrap();
    let start = Instant::now();
    for args in [
        &["bomb.png"][..],
        &["-rm", "bomb.png"],
        &["-t", "blur:1", "bomb.png"],
        &["-find", "1", "bomb.png"],
        &["inspect", "bomb.png"],
        &["strip", "bomb.png"],
        &["compare", "ok.png", "bomb.png"],
        &["transform", "bomb.png", "--apply", "jpeg:80"],
        &["embed", "bomb.png", "--key", "1"],
        &["detect", "bomb.png", "--key", "1"],
        &["calibrate", "bomb.png", "ok.png"],
    ] {
        stopped(&batash(dir, args), "3600.0 megapixels");
    }
    // sweep reports the picture, skips it and goes on.
    let sweep = batash(dir, &["sweep", "bomb.png", "--out", "runs.jsonl"]);
    stopped(&sweep, "3600.0 megapixels");
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!dir.join("bomb.clean.png").exists() && !dir.join("artifacts").exists());
}

#[test]
fn limits_can_be_changed_or_forced() {
    let dir = folder();
    let dir = dir.path();
    stopped(
        &batash(dir, &["-rm", "ok.png", "-max-mp", "0.01"]),
        "limit 0.01",
    );
    stopped(&batash(dir, &["-rm", "ok.png", "-max-mb", "0.0001"]), "MB");
    stopped(
        &batash(dir, &["inspect", "ok.png", "--max-mp", "0.01"]),
        "limit 0.01",
    );
    assert!(!dir.join("ok.clean.png").exists());

    let forced = [
        "-rm", "ok.png", "-max-mp", "0.01", "-max-mb", "0.0001", "-force",
    ];
    let out = batash(dir, &forced);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("forced"));
    assert!(dir.join("ok.clean.png").exists());
    // Force is about size only.
    assert!(
        !batash(dir, &forced).status.success(),
        "-force must not overwrite"
    );
    assert!(
        batash(dir, &["inspect", "ok.png", "--max-mp", "0.01", "-force"])
            .status
            .success()
    );
    assert!(!batash(dir, &["ok.png", "-max-mp", "0"]).status.success());
}

#[test]
fn one_stopped_picture_does_not_stop_a_folder() {
    let dir = folder();
    let dir = dir.path();
    fs::write(dir.join("bomb.png"), bomb()).unwrap();
    stopped(
        &batash(dir, &["-rm", "-in", ".", "-out", "clean"]),
        "bomb.png",
    );
    assert!(dir.join("clean/ok.png").exists());
}

#[test]
fn crafted_files_with_countless_parts_or_huge_extras_stop() {
    let dir = folder();
    let dir = dir.path();
    let picture = fs::read(dir.join("ok.png")).unwrap();
    let mut parts = picture[..33].to_vec();
    parts.extend(chunk(b"tEXt", b"a\0b").repeat(20_000));
    parts.extend(&picture[33..]);
    fs::write(dir.join("parts.png"), &parts).unwrap();
    stopped(&batash(dir, &["parts.png"]), "10000 separate parts");
    assert!(batash(dir, &["parts.png", "-force"]).status.success());

    let mut heavy = picture;
    heavy.resize(heavy.len() + 21 * 1024 * 1024, 0);
    fs::write(dir.join("heavy.png"), heavy).unwrap();
    stopped(&batash(dir, &["heavy.png"]), "besides the picture");
}

#[test]
fn enlarging_past_the_limit_stops() {
    let dir = folder();
    let dir = dir.path();
    let args = ["-t", "resize:4", "ok.png", "-max-mp", "0.1"];
    stopped(&batash(dir, &args), "resize:4 claims 800 x 400");
    let lab = [
        "transform",
        "ok.png",
        "--apply",
        "resize:4",
        "--max-mp",
        "0.1",
    ];
    stopped(&batash(dir, &lab), "resize:4");
    assert!(
        batash(dir, &["-t", "resize:0.5", "ok.png", "-max-mp", "0.1"])
            .status
            .success()
    );
}
