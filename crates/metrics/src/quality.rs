use image::DynamicImage;
use serde::Serialize;
use thiserror::Error;

use crate::{
    plane::{Plane, over_white},
    spectral::spectral_summary,
};

const WINDOW: usize = 11;
const SIGMA: f64 = 1.5;
const C1: f64 = 0.01 * 0.01;
const C2: f64 = 0.03 * 0.03;
/// Per-scale exponents from Wang, Simoncelli and Bovik (2003).
const SCALE_WEIGHTS: [f64; 5] = [0.0448, 0.2856, 0.3001, 0.2363, 0.1333];

#[derive(Debug, Error, PartialEq, Eq)]
#[error("images differ in size: {reference:?} and {other:?}")]
pub struct SizeMismatch {
    pub reference: (u32, u32),
    pub other: (u32, u32),
}

/// How far an image is from its reference, both composited on white.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Quality {
    /// Over the RGB channels, in dB. Infinite for identical images, which
    /// JSON shows as `null`; see `identical`.
    pub psnr: f64,
    /// On luma. `None` if a side is shorter than 11 pixels.
    pub ssim: Option<f64>,
    /// On luma. `None` if a side is shorter than 176 pixels.
    pub ms_ssim: Option<f64>,
    /// Change in the share of energy in the high band. Positive means the
    /// image gained fine detail or noise. A flat image counts as zero.
    pub hf_energy_delta: f64,
    /// No visible pixel differs.
    pub identical: bool,
}

/// Compares two images of the same size.
pub fn compare(reference: &DynamicImage, other: &DynamicImage) -> Result<Quality, SizeMismatch> {
    let size = |i: &DynamicImage| (i.width(), i.height());
    if size(reference) != size(other) {
        return Err(SizeMismatch {
            reference: size(reference),
            other: size(other),
        });
    }

    let mse = rgb_mse(reference, other);
    let (a, b) = (Plane::luma(reference), Plane::luma(other));
    let high = |p| spectral_summary(p).map_or(0.0, |s| s.high);
    Ok(Quality {
        psnr: -10.0 * mse.log10(),
        ssim: ssim(&a, &b),
        ms_ssim: ms_ssim(&a, &b),
        hf_energy_delta: high(&b) - high(&a),
        identical: mse == 0.0,
    })
}

fn rgb_mse(a: &DynamicImage, b: &DynamicImage) -> f64 {
    let (a, b) = (a.to_rgba16(), b.to_rgba16());
    let sum: f64 = a
        .pixels()
        .zip(b.pixels())
        .map(|(p, q)| {
            let (p, q) = (over_white(p.0), over_white(q.0));
            (0..3).map(|c| (p[c] - q[c]).powi(2)).sum::<f64>()
        })
        .sum();
    sum / (3 * a.pixels().len()) as f64
}

/// Mean SSIM with the standard 11x11 Gaussian window (sigma 1.5), counting
/// only windows that lie fully inside the image.
///
/// # Panics
/// If the planes differ in size.
pub fn ssim(a: &Plane, b: &Plane) -> Option<f64> {
    ssim_terms(a, b).map(|(ssim, _)| ssim)
}

/// Five-scale SSIM.
///
/// # Panics
/// If the planes differ in size.
pub fn ms_ssim(a: &Plane, b: &Plane) -> Option<f64> {
    let last = SCALE_WEIGHTS.len() - 1;
    if a.width().min(a.height()) >> last < WINDOW {
        return None;
    }
    let (mut a, mut b) = (a.clone(), b.clone());
    let mut product = 1.0;
    for (scale, weight) in SCALE_WEIGHTS.into_iter().enumerate() {
        let (full, contrast) = ssim_terms(&a, &b)?;
        // Brightness is only compared at the coarsest scale. Negative values
        // are clamped because a fractional power of them is undefined.
        let term = if scale == last { full } else { contrast };
        product *= term.max(0.0).powf(weight);
        if scale < last {
            (a, b) = (halve(&a), halve(&b));
        }
    }
    Some(product)
}

/// Mean of the full SSIM map, and of its contrast-structure part alone.
///
/// Works one output row at a time, so memory grows with the image's width
/// rather than its area.
fn ssim_terms(a: &Plane, b: &Plane) -> Option<(f64, f64)> {
    assert_eq!(
        (a.width(), a.height()),
        (b.width(), b.height()),
        "planes differ in size"
    );
    let (width, height) = (a.width(), a.height());
    if width < WINDOW || height < WINDOW {
        return None;
    }

    let weights = gaussian();
    let mut columns = vec![[0.0_f64; 5]; width];
    let (mut ssim_sum, mut contrast_sum) = (0.0, 0.0);

    for top in 0..=height - WINDOW {
        columns.fill([0.0; 5]);
        for (dy, weight) in weights.iter().enumerate() {
            let row = (top + dy) * width..(top + dy + 1) * width;
            let pixels = a.data()[row.clone()].iter().zip(&b.data()[row]);
            for (sums, (&p, &q)) in columns.iter_mut().zip(pixels) {
                for (sum, v) in sums.iter_mut().zip([p, q, p * p, q * q, p * q]) {
                    *sum += weight * v;
                }
            }
        }
        for window in columns.windows(WINDOW) {
            let mut m = [0.0; 5];
            for (sums, weight) in window.iter().zip(&weights) {
                for (total, v) in m.iter_mut().zip(sums) {
                    *total += weight * v;
                }
            }
            let [ma, mb, aa, bb, ab] = m;
            let (var_a, var_b, cov) = (aa - ma * ma, bb - mb * mb, ab - ma * mb);
            let contrast = (2.0 * cov + C2) / (var_a + var_b + C2);
            let brightness = (2.0 * ma * mb + C1) / (ma * ma + mb * mb + C1);
            contrast_sum += contrast;
            ssim_sum += brightness * contrast;
        }
    }

    let count = ((width - WINDOW + 1) * (height - WINDOW + 1)) as f64;
    Some((ssim_sum / count, contrast_sum / count))
}

fn gaussian() -> [f64; WINDOW] {
    let centre = (WINDOW / 2) as f64;
    let raw: [f64; WINDOW] =
        std::array::from_fn(|i| (-(i as f64 - centre).powi(2) / (2.0 * SIGMA * SIGMA)).exp());
    let total: f64 = raw.iter().sum();
    raw.map(|v| v / total)
}

/// Averages 2x2 blocks. An odd last row or column is dropped.
fn halve(p: &Plane) -> Plane {
    let (width, height) = (p.width() / 2, p.height() / 2);
    let data = (0..width * height)
        .map(|i| {
            let at = 2 * (i / width) * p.width() + 2 * (i % width);
            let below = at + p.width();
            let d = p.data();
            (d[at] + d[at + 1] + d[below] + d[below + 1]) / 4.0
        })
        .collect();
    Plane::new(width, height, data)
}
