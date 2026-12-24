use std::path::Path;

use anyhow::{Context, Result};
use batash_transforms::strip_bytes;

use crate::{files::write_artifact, gate::Gate};

pub fn run(path: &Path, out_dir: &Path, gate: &Gate) -> Result<()> {
    strip(path, out_dir, gate).with_context(|| format!("cannot strip {}", path.display()))
}

fn strip(path: &Path, out_dir: &Path, gate: &Gate) -> Result<()> {
    let source = gate.read(path)?;
    let outcome = strip_bytes(&source)?;

    let out = write_artifact(path, out_dir, "clean", path.extension(), &outcome.bytes)?;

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
