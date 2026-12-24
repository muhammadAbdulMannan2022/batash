use std::path::Path;

use anyhow::Result;
use batash_metrics::Quality;

use crate::gate::Gate;

pub fn run(reference: &Path, image: &Path, json: bool, gate: &Gate) -> Result<()> {
    let q = batash_metrics::compare(&gate.open(reference)?, &gate.open(image)?)?;
    if json {
        println!("{}", serde_json::to_string(&q)?);
    } else {
        print_quality(&q);
    }
    Ok(())
}

pub fn print_quality(q: &Quality) {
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
}
