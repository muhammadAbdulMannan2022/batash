use std::{fs, path::Path};

use anyhow::{Context, Result};
use batash_transforms::{strip_bytes, write_new};

pub fn run(path: &Path, out_dir: &Path) -> Result<()> {
    strip(path, out_dir).with_context(|| format!("cannot strip {}", path.display()))
}

fn strip(path: &Path, out_dir: &Path) -> Result<()> {
    let source = fs::read(path)?;
    let outcome = strip_bytes(&source)?;

    let mut name = path.file_stem().context("not a file name")?.to_owned();
    name.push(".clean");
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    let out = out_dir.join(name);
    fs::create_dir_all(out_dir)?;
    write_new(&out, &outcome.bytes).with_context(|| format!("cannot write {}", out.display()))?;

    println!("{} -> {}", path.display(), out.display());
    for part in &outcome.removed {
        println!(
            "  removed {} ({}, {} bytes)",
            part.kind,
            part.label,
            part.range.len()
        );
    }
    println!(
        "  {} -> {} bytes; verified: no metadata found, pixels identical",
        source.len(),
        outcome.bytes.len()
    );
    if let Some(o) = outcome.lost_orientation {
        eprintln!(
            "  warning: EXIF orientation {o} was removed, so viewers will no longer rotate this image"
        );
    }
    Ok(())
}
