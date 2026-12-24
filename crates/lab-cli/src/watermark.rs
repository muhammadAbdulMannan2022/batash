use std::{io::Cursor, path::Path};

use anyhow::{Result, ensure};
use batash_metrics::{Plane, compare};
use batash_watermark::Detector;
use image::ImageFormat;

use crate::{files, gate::Gate};

pub fn embed(path: &Path, key: u64, strength: f64, out_dir: &Path, gate: &Gate) -> Result<()> {
    check_strength(strength)?;
    let image = gate.open(path)?;
    let marked = batash_watermark::embed(&image, key, strength);
    let mut png = Cursor::new(Vec::new());
    marked.write_to(&mut png, ImageFormat::Png)?;
    let out = files::write_artifact(path, out_dir, "marked", Some("png".as_ref()), png.get_ref())?;
    println!("{} -> {}", path.display(), out.display());
    println!("  psnr {:.2} dB", compare(&image, &marked)?.psnr);
    Ok(())
}

pub fn detect(path: &Path, key: u64, threshold: f64, gate: &Gate) -> Result<()> {
    let score = Detector::new(&Plane::luma(&gate.open(path)?)).score(key);
    let verdict = if score > threshold {
        "DETECTED"
    } else {
        "not detected"
    };
    println!(
        "{}: {verdict} (score {score:.2}, threshold {threshold})",
        path.display()
    );
    Ok(())
}

pub fn check_strength(strength: f64) -> Result<()> {
    ensure!(
        strength > 0.0 && strength.is_finite(),
        "--strength must be a positive number"
    );
    Ok(())
}
