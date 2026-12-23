//! An open, keyed watermark used as ground truth for robustness experiments.
//!
//! Each whole 8x8 block of luma gets a small amount added to or taken from 15
//! mid-frequency DCT coefficients. The key decides every sign. The detector
//! needs only the key, not the original image, and correlates the coefficients
//! with the same signs.
//!
//! This is a measuring instrument, not a security feature. It relies on the
//! block grid staying in place, so cropping or resizing defeats it.

use std::sync::LazyLock;

use batash_metrics::Plane;
use image::{DynamicImage, RgbaImage};

const BLOCK: usize = 8;
/// Coefficients per block: those whose indices sum to 3, 4 or 5.
const COEFFICIENTS: usize = 15;
/// One 8-bit brightness step, on the `0..=1` scale of [`Plane`].
const STEP: f64 = 1.0 / 255.0;

/// Default embedding amplitude, in 8-bit brightness steps.
pub const DEFAULT_STRENGTH: f64 = 2.0;

/// Default score above which the watermark counts as found. Chance alone exceeds
/// it about once in 3.5 million tries.
pub const DEFAULT_THRESHOLD: f64 = 5.0;

type Basis = [[f64; BLOCK * BLOCK]; COEFFICIENTS];

/// Orthonormal DCT-II basis images for the chosen coefficients.
static BASIS: LazyLock<Basis> = LazyLock::new(|| {
    let cosine = |k: usize, n: usize| {
        let scale = if k == 0 { 1.0_f64 } else { 2.0 } / BLOCK as f64;
        let angle = std::f64::consts::PI * (2 * n + 1) as f64 * k as f64 / (2 * BLOCK) as f64;
        scale.sqrt() * angle.cos()
    };
    let mut basis = [[0.0; BLOCK * BLOCK]; COEFFICIENTS];
    let chosen = (3..=5).flat_map(|sum| (0..=sum).map(move |u| (u, sum - u)));
    for (image, (u, v)) in basis.iter_mut().zip(chosen) {
        for (i, value) in image.iter_mut().enumerate() {
            *value = cosine(u, i % BLOCK) * cosine(v, i / BLOCK);
        }
    }
    basis
});

/// SplitMix64 finaliser: a fast, well-mixed bijection.
fn mix(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The key's signs for one block. They depend only on key and position, so
/// neither image size nor processing order can change them.
fn signs(key: u64, column: usize, row: usize) -> [f64; COEFFICIENTS] {
    let bits = mix(mix(mix(key) ^ column as u64) ^ row as u64);
    std::array::from_fn(|i| if bits >> i & 1 == 1 { 1.0 } else { -1.0 })
}

/// Returns a marked 8-bit copy. Alpha is unchanged, and partial blocks at the
/// right and bottom edges are left alone.
pub fn embed(image: &DynamicImage, key: u64, strength: f64) -> DynamicImage {
    let mut out: RgbaImage = image.to_rgba8();
    let (columns, rows) = (out.width() as usize / BLOCK, out.height() as usize / BLOCK);
    for row in 0..rows {
        for column in 0..columns {
            let signs = signs(key, column, row);
            for i in 0..BLOCK * BLOCK {
                let pattern: f64 = BASIS.iter().zip(signs).map(|(b, sign)| sign * b[i]).sum();
                let (x, y) = (column * BLOCK + i % BLOCK, row * BLOCK + i / BLOCK);
                // The same change to R, G and B moves luma by that amount.
                for channel in &mut out.get_pixel_mut(x as u32, y as u32).0[..3] {
                    let value = f64::from(*channel) + strength * pattern;
                    *channel = value.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    if image.color().has_alpha() {
        out.into()
    } else {
        DynamicImage::from(out).to_rgb8().into()
    }
}

/// An image's coefficients, prepared once and then scored against any key.
pub struct Detector {
    columns: usize,
    blocks: Vec<[f64; COEFFICIENTS]>,
    norm: f64,
}

impl Detector {
    pub fn new(image: &Plane) -> Self {
        let columns = image.width() / BLOCK;
        let rows = image.height() / BLOCK;
        let blocks: Vec<_> = (0..columns * rows)
            .map(|i| normalised_block(image, i % columns, i / columns))
            .collect();
        let norm = blocks.iter().flatten().map(|v| v * v).sum::<f64>().sqrt();
        Self {
            columns,
            blocks,
            norm,
        }
    }

    /// Evidence that `key` was embedded, in standard deviations.
    ///
    /// For a key that was not used, the score has mean 0 and deviation 1
    /// whatever the image contains, because the signs are independent of it.
    /// An image with nothing to measure scores 0.
    pub fn score(&self, key: u64) -> f64 {
        if self.norm == 0.0 {
            return 0.0;
        }
        let sum: f64 = self
            .blocks
            .iter()
            .enumerate()
            .map(|(i, block)| {
                let signs = signs(key, i % self.columns, i / self.columns);
                block.iter().zip(signs).map(|(v, s)| v * s).sum::<f64>()
            })
            .sum();
        sum / self.norm
    }
}

/// Coefficients divided by their block's own activity, so that busy texture
/// does not drown out the evidence from smooth areas.
fn normalised_block(image: &Plane, column: usize, row: usize) -> [f64; COEFFICIENTS] {
    let mut out = [0.0; COEFFICIENTS];
    for y in 0..BLOCK {
        let start = (row * BLOCK + y) * image.width() + column * BLOCK;
        let pixels = &image.data()[start..start + BLOCK];
        for (value, basis) in out.iter_mut().zip(BASIS.iter()) {
            let line = &basis[y * BLOCK..(y + 1) * BLOCK];
            *value += pixels.iter().zip(line).map(|(p, b)| p * b).sum::<f64>();
        }
    }
    let activity = (out.iter().map(|v| v * v).sum::<f64>() / COEFFICIENTS as f64).sqrt();
    // The added step keeps rounding noise in flat blocks from being amplified.
    out.map(|v| v / (activity + STEP))
}
