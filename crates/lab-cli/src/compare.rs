use std::path::Path;

use anyhow::{Context, Result};
use image::{DynamicImage, ImageReader};

pub fn run(reference: &Path, image: &Path, json: bool) -> Result<()> {
    let q = batash_metrics::compare(&open(reference)?, &open(image)?)?;
    if json {
        println!("{}", serde_json::to_string(&q)?);
        return Ok(());
    }
    let score = |v: Option<f64>| v.map_or("n/a (image too small)".into(), |v| format!("{v:.6}"));
    if q.identical {
        println!("psnr             identical");
    } else {
        println!("psnr             {:.3} dB", q.psnr);
    }
    println!("ssim             {}", score(q.ssim));
    println!("ms-ssim          {}", score(q.ms_ssim));
    println!(
        "hf energy delta  {:+.4} percentage points",
        q.hf_energy_delta * 100.0
    );
    Ok(())
}

fn open(path: &Path) -> Result<DynamicImage> {
    let context = || format!("cannot open {}", path.display());
    ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .with_context(context)?
        .decode()
        .with_context(context)
}
