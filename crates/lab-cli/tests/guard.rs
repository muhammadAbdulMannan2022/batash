use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

const POLICY: &str = include_str!("../default-policy.toml");

fn guard(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_batash"))
        .current_dir(dir)
        .arg("guard")
        .args(args)
        .output()
        .unwrap()
}

/// Runs guard on `in/` and returns the exit code and one result per file name.
fn check(dir: &Path, out: &str, policy: &str) -> (i32, Vec<(String, Value)>) {
    fs::write(dir.join("policy.toml"), policy).unwrap();
    let run = guard(dir, &["in", "-out", out, "-policy", "policy.toml", "-json"]);
    let text = String::from_utf8(run.stdout).unwrap();
    let rows = text
        .lines()
        .map(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            let name = Path::new(row["path"].as_str().unwrap())
                .file_name()
                .unwrap();
            (name.to_str().unwrap().to_owned(), row)
        })
        .collect();
    (run.status.code().unwrap(), rows)
}

fn verdict<'a>(rows: &'a [(String, Value)], name: &str) -> &'a str {
    row(rows, name)["verdict"].as_str().unwrap()
}

fn row<'a>(rows: &'a [(String, Value)], name: &str) -> &'a Value {
    &rows.iter().find(|(n, _)| n == name).unwrap().1
}

fn with(changes: &[(&str, &str)]) -> String {
    changes.iter().fold(POLICY.to_owned(), |text, (from, to)| {
        assert!(text.contains(from), "{from}");
        text.replace(from, to)
    })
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

/// EXIF with a GPS directory holding one version field.
fn gps() -> Vec<u8> {
    let mut t = b"II*\0\x08\0\0\0\x01\0\x25\x88\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0".to_vec();
    t.extend(b"\x01\0\0\0\x01\0\x04\0\0\0\x02\x03\0\0\0\0\0\0");
    t
}

/// A folder `in/` with one file for every rule.
fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in");
    fs::create_dir(&input).unwrap();
    let plain = input.join("plain.png");
    image::RgbImage::from_fn(40, 30, |x, y| image::Rgb([x as u8, y as u8, 7]))
        .save(&plain)
        .unwrap();
    let png = fs::read(&plain).unwrap();
    let insert = |chunk: &[u8]| [&png[..33], chunk, &png[33..]].concat();
    let save = |name: &str, bytes: &[u8]| fs::write(input.join(name), bytes).unwrap();
    save("gps.png", &insert(&chunk(b"eXIf", &gps())));
    save("comment.png", &insert(&chunk(b"tEXt", b"Comment\0hello")));
    save("ai.png", &insert(&chunk(b"tEXt", b"parameters\0a cat")));
    save("attached.png", &[&png[..], b"PK\x03\x04 hidden"].concat());
    dir
}

#[test]
fn the_built_in_rules_sort_every_file() {
    let dir = folder();
    let (code, rows) = check(dir.path(), "out", POLICY);
    assert_eq!(code, 3);
    assert_eq!(rows.len(), 5);
    assert_eq!(verdict(&rows, "plain.png"), "pass");
    assert_eq!(verdict(&rows, "gps.png"), "clean");
    assert_eq!(verdict(&rows, "comment.png"), "clean");
    assert_eq!(verdict(&rows, "ai.png"), "clean");
    assert_eq!(verdict(&rows, "attached.png"), "block");

    let read = |path: &str| fs::read(dir.path().join(path)).unwrap();
    assert_eq!(read("out/plain.png"), read("in/plain.png"));
    assert_eq!(read("out/gps.png"), read("in/plain.png"));
    assert!(!dir.path().join("out/attached.png").exists());

    let ai = row(&rows, "ai.png");
    assert_eq!(ai["ai_label"], true);
    assert!(ai["notes"][0].as_str().unwrap().contains("lost that label"));
}

#[test]
fn every_rule_works_in_every_mode() {
    let dir = folder();
    let mut n = 0;
    for (setting, default, file) in [
        ("location", "clean", "gps.png"),
        ("hidden_files", "block", "attached.png"),
        ("other_metadata", "clean", "comment.png"),
    ] {
        for (mode, expected) in [("allow", "pass"), ("clean", "clean"), ("block", "block")] {
            n += 1;
            // Turn the other rules off, so that only this one can act.
            let mut policy = POLICY.to_owned();
            for (other, value) in [
                ("location", "clean"),
                ("hidden_files", "block"),
                ("other_metadata", "clean"),
            ] {
                let new = if other == setting { mode } else { "allow" };
                policy = policy.replace(
                    &format!("\n{other} = \"{value}\""),
                    &format!("\n{other} = \"{new}\""),
                );
            }
            assert!(
                policy.contains(&format!("{setting} = \"{mode}\"")),
                "{default}"
            );
            let (_, rows) = check(dir.path(), &format!("out{n}"), &policy);
            assert_eq!(verdict(&rows, file), expected, "{setting} = {mode}");
            for (name, row) in rows.iter().filter(|(name, _)| name != file) {
                // GPS data and AI settings are metadata too.
                if setting == "other_metadata" && ["gps.png", "ai.png"].contains(&name.as_str()) {
                    assert_eq!(row["verdict"], expected, "{name}");
                    continue;
                }
                assert_eq!(row["verdict"], "pass", "{setting} = {mode}: {name}");
            }
        }
    }
    let policy = with(&[("ai_label = \"allow\"", "ai_label = \"block\"")]);
    let (_, rows) = check(dir.path(), "ai", &policy);
    assert_eq!(verdict(&rows, "ai.png"), "block");
    let policy = with(&[("\"jpeg\", \"png\"", "\"jpeg\"")]);
    let (_, rows) = check(dir.path(), "formats", &policy);
    assert!(rows.iter().all(|(_, row)| row["verdict"] == "block"));
}

#[test]
fn removing_one_thing_keeps_the_rest() {
    let dir = folder();
    let png = fs::read(dir.path().join("in/gps.png")).unwrap();
    let both = [
        &png[..33],
        &chunk(b"tEXt", b"Comment\0hello")[..],
        &png[33..],
    ]
    .concat();
    fs::write(dir.path().join("in/both.png"), both).unwrap();
    let policy = with(&[("other_metadata = \"clean\"", "other_metadata = \"allow\"")]);
    let (_, rows) = check(dir.path(), "out", &policy);
    assert_eq!(
        row(&rows, "both.png")["removed"],
        serde_json::json!(["EXIF"])
    );
    assert_eq!(
        fs::read(dir.path().join("out/both.png")).unwrap(),
        fs::read(dir.path().join("in/comment.png")).unwrap()
    );
}

#[test]
fn what_cannot_be_checked_never_passes() {
    let dir = folder();
    let input = dir.path().join("in");
    let png = fs::read(input.join("plain.png")).unwrap();
    fs::write(input.join("program.png"), b"\x7fELF not a picture").unwrap();
    fs::write(input.join("notes.txt"), b"hello").unwrap();
    fs::write(input.join("empty.png"), b"").unwrap();
    fs::write(input.join("cut.png"), &png[..png.len() / 2]).unwrap();
    // Sound structure, but pixel data that cannot be decoded.
    let bad = [
        &png[..33],
        &chunk(b"IDAT", b"rubbish")[..],
        &chunk(b"IEND", b""),
    ]
    .concat();
    fs::write(input.join("rubbish.png"), bad).unwrap();
    let odd_exif = [&png[..33], &chunk(b"eXIf", b"unreadable")[..], &png[33..]].concat();
    fs::write(input.join("odd.png"), odd_exif).unwrap();

    let policy = with(&[
        ("location = \"clean\"", "location = \"block\""),
        ("other_metadata = \"clean\"", "other_metadata = \"allow\""),
    ]);
    let (code, rows) = check(dir.path(), "out", &policy);
    assert_eq!(code, 3);
    for name in [
        "program.png",
        "notes.txt",
        "empty.png",
        "cut.png",
        "rubbish.png",
        "odd.png",
    ] {
        assert_eq!(verdict(&rows, name), "block", "{name}");
        assert!(!dir.path().join("out").join(name).exists(), "{name}");
    }
}

#[test]
fn limits_block_and_cannot_be_forced() {
    let dir = folder();
    let policy = with(&[("max_megapixels = 100", "max_megapixels = 0.001")]);
    let (code, rows) = check(dir.path(), "out", &policy);
    assert_eq!(code, 3);
    let reason = row(&rows, "plain.png")["reasons"][0].as_str().unwrap();
    assert!(
        reason.contains("megapixels") && !reason.contains("-force"),
        "{reason}"
    );
    for extra in [&["-force"][..], &["-max-mp", "900"]] {
        let args = [&["in", "-out", "forced"], extra].concat();
        assert!(!guard(dir.path(), &args).status.success());
        assert!(!dir.path().join("forced").exists());
    }
}

#[cfg(unix)]
#[test]
fn links_and_strange_names_are_harmless() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = folder();
    let input = dir.path().join("in");
    fs::create_dir(input.join("sub")).unwrap();
    fs::copy(input.join("plain.png"), input.join("sub/deep.png")).unwrap();
    fs::write(dir.path().join("secret.png"), "private").unwrap();
    symlink(dir.path().join("secret.png"), input.join("link.png")).unwrap();
    symlink(dir.path(), input.join("loop")).unwrap();
    fs::write(input.join("x\nPASS  fake.png\x1b[2J"), b"bad").unwrap();

    let out = guard(dir.path(), &["in", "-out", "out"]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        !text.contains('\x1b') && !text.contains("\nPASS  fake.png"),
        "{text}"
    );
    assert!(
        text.contains("BLOCK  in/link.png") && text.contains("BLOCK  in/loop"),
        "{text}"
    );
    assert!(dir.path().join("out/sub/deep.png").exists());
    let mode = fs::metadata(dir.path().join("out/plain.png"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0, "never executable");
}

#[test]
fn problems_on_our_side_are_errors() {
    let dir = folder();
    assert_eq!(check(dir.path(), "out", POLICY).0, 3);
    // Running again must not overwrite, and must not claim success.
    let (code, rows) = check(dir.path(), "out", POLICY);
    assert_eq!(code, 1);
    assert_eq!(verdict(&rows, "plain.png"), "error");

    let nested = guard(dir.path(), &["in", "-out", "in/out"]);
    assert!(String::from_utf8_lossy(&nested.stderr).contains("must not be inside"));
    assert!(!dir.path().join("in/out").exists());
    let missing = guard(dir.path(), &["missing.png", "-out", "other"]);
    assert_eq!(missing.status.code(), Some(1));
}

#[test]
fn mistakes_in_a_policy_are_refused() {
    let dir = folder();
    for (from, to) in [
        ("hidden_files =", "hiden_files ="),
        ("hidden_files = \"block\"", "hidden_files = \"blok\""),
        ("hidden_files = \"block\"", ""),
        ("ai_label = \"allow\"", "ai_label = \"clean\""),
        ("max_file_mb = 50", "max_file_mb = 0"),
        ("max_file_mb = 50", "max_file_mb = nan"),
        ("[\"jpeg\", \"png\", \"webp\"]", "[]"),
        ("[\"jpeg\", \"png\", \"webp\"]", "[\"gif\"]"),
    ] {
        let (code, rows) = check(dir.path(), "out", &with(&[(from, to)]));
        assert_eq!((code, rows.len()), (1, 0), "{to}");
    }
    assert!(!dir.path().join("out").exists());
}

#[test]
fn a_location_split_over_two_jpeg_segments_is_found() {
    let dir = folder();
    let path = dir.path().join("in/split.jpg");
    image::open(dir.path().join("in/plain.png"))
        .unwrap()
        .save(&path)
        .unwrap();
    let jpeg = fs::read(&path).unwrap();
    let segment = |number: u8, data: &[u8]| {
        let mut body = vec![b'J', b'P', 0, 1, 0, 0, 0, number];
        body.extend(b"\0\0\x01\0jumb");
        body.extend(data);
        let mut out = vec![0xff, 0xeb];
        out.extend(u16::try_from(body.len() + 2).unwrap().to_be_bytes());
        out.extend(body);
        out
    };
    let first = segment(1, b"\0\0\0\x1ejumdc2pa....exif:GPSLat");
    let second = segment(2, b"itude: 23.8");
    fs::write(&path, [&jpeg[..2], &first, &second, &jpeg[2..]].concat()).unwrap();

    let policy = with(&[("other_metadata = \"clean\"", "other_metadata = \"allow\"")]);
    let (_, rows) = check(dir.path(), "out", &policy);
    assert_eq!(verdict(&rows, "split.jpg"), "clean");
    // Both halves are gone, not just one.
    assert_eq!(fs::read(dir.path().join("out/split.jpg")).unwrap(), jpeg);
}

#[test]
fn hidden_files_and_scripts_follow_their_own_rule() {
    let dir = folder();
    let input = dir.path().join("in");
    let png = fs::read(input.join("plain.png")).unwrap();
    let insert = |chunk: &[u8]| [&png[..33], chunk, &png[33..]].concat();
    let save = |name: &str, bytes: &[u8]| fs::write(input.join(name), bytes).unwrap();
    save("script.png", &insert(&chunk(b"tEXt", b"Comment\0<?php x")));
    save("stuck.png", &insert(&chunk(b"sPLT", b"<?php x")));
    save("packed.png", &insert(&chunk(b"zTXt", b"a\0\0rubbish")));
    save("shell.php", &png);
    save("photo.jpg", &png);
    save("upload", &png);
    save("really.png", b"PK\x03\x04");

    for (mode, expected) in [
        ("block", ["block", "block", "block"]),
        ("clean", ["clean", "block", "clean"]),
        ("allow", ["pass", "pass", "pass"]),
    ] {
        let policy = with(&[
            (
                "hidden_files = \"block\"",
                &format!("hidden_files = \"{mode}\""),
            ),
            ("other_metadata = \"clean\"", "other_metadata = \"allow\""),
            ("location = \"clean\"", "location = \"allow\""),
        ]);
        let (_, rows) = check(dir.path(), mode, &policy);
        for (name, expected) in ["script.png", "stuck.png", "packed.png"]
            .iter()
            .zip(expected)
        {
            assert_eq!(verdict(&rows, name), expected, "{name}, {mode}");
        }
        assert_eq!(verdict(&rows, "shell.php"), "block");
        assert_eq!(verdict(&rows, "upload"), "pass");
        assert_eq!(verdict(&rows, "photo.jpg"), "pass");
        let note = row(&rows, "photo.jpg")["notes"][0].as_str().unwrap();
        assert!(note.contains("really a PNG"), "{note}");
        let reason = row(&rows, "really.png")["reasons"][0].as_str().unwrap();
        assert!(reason.contains("a ZIP archive"), "{reason}");
    }
}
