use image::DynamicImage;
use rustfft::{FftPlanner, num_complex::Complex};
use serde::Serialize;

/// Upper edge of the low band, as a fraction of the Nyquist frequency.
const LOW_EDGE: f64 = 0.25;
/// Upper edge of the mid band, as a fraction of the Nyquist frequency.
const MID_EDGE: f64 = 0.5;

/// Share of non-DC luma energy per radial frequency band. The shares sum to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SpectralSummary {
    pub low: f64,
    pub mid: f64,
    /// Everything from half of Nyquist up, including the spectrum's corners.
    pub high: f64,
}

/// Gamma-encoded BT.601 luma in `0..=1`, with transparency composited on white.
pub fn luma_over_white(image: &DynamicImage) -> Vec<f64> {
    image
        .to_rgba16()
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0.map(|v| f64::from(v) / 65535.0);
            (0.299 * r + 0.587 * g + 0.114 * b) * a + (1.0 - a)
        })
        .collect()
}

/// Radial energy split of a row-major luma plane.
///
/// The mean is removed and a Hann window applied first, so brightness and the
/// jump between opposite edges do not leak into the bands. Returns `None` when
/// there is no variation to measure.
///
/// # Panics
/// If `luma.len() != width * height`.
pub fn spectral_summary(luma: &[f64], width: usize, height: usize) -> Option<SpectralSummary> {
    assert_eq!(luma.len(), width * height, "luma plane size mismatch");
    if luma.is_empty() {
        return None;
    }

    let mean = luma.iter().sum::<f64>() / luma.len() as f64;
    if luma.iter().all(|v| (v - mean).abs() < 1e-9) {
        return None;
    }

    let (wx, wy) = (hann(width), hann(height));
    let mut rows: Vec<Complex<f64>> = luma
        .iter()
        .enumerate()
        .map(|(i, v)| Complex::new((v - mean) * wx[i % width] * wy[i / width], 0.0))
        .collect();

    let mut planner = FftPlanner::new();
    planner.plan_fft_forward(width).process(&mut rows);
    let mut columns = vec![Complex::default(); rows.len()];
    for (y, row) in rows.chunks_exact(width).enumerate() {
        for (x, v) in row.iter().enumerate() {
            columns[x * height + y] = *v;
        }
    }
    planner.plan_fft_forward(height).process(&mut columns);

    let mut bands = [0.0_f64; 3];
    for (i, v) in columns.iter().enumerate() {
        // The DC bin is excluded: windowing puts a little of the mean back.
        if i == 0 {
            continue;
        }
        let radius = 2.0 * frequency(i / height, width).hypot(frequency(i % height, height));
        let band = if radius < LOW_EDGE {
            0
        } else if radius < MID_EDGE {
            1
        } else {
            2
        };
        bands[band] += v.norm_sqr();
    }

    let total: f64 = bands.iter().sum();
    (total > 0.0).then(|| SpectralSummary {
        low: bands[0] / total,
        mid: bands[1] / total,
        high: bands[2] / total,
    })
}

/// Absolute frequency of an FFT bin in cycles per pixel, `0..=0.5`.
fn frequency(bin: usize, len: usize) -> f64 {
    bin.min(len - bin) as f64 / len as f64
}

/// Periodic Hann window. Offset by half a sample so that no weight is zero,
/// which keeps one- and two-pixel-wide images measurable.
fn hann(len: usize) -> Vec<f64> {
    (0..len)
        .map(|i| {
            let phase = std::f64::consts::TAU * (i as f64 + 0.5) / len as f64;
            0.5 - 0.5 * phase.cos()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diagonal-free sinusoid with the given cycles per pixel on each axis.
    fn wave(width: usize, height: usize, fx: f64, fy: f64) -> Vec<f64> {
        (0..width * height)
            .map(|i| {
                let (x, y) = ((i % width) as f64, (i / width) as f64);
                0.5 + 0.4 * (std::f64::consts::TAU * (fx * x + fy * y)).sin()
            })
            .collect()
    }

    #[test]
    fn sinusoids_land_in_their_band_on_either_axis() {
        // Non-square and non-power-of-two, to catch swapped axes.
        let (w, h) = (120, 70);
        for (freq, expected) in [(0.05, 0), (0.18, 1), (0.4, 2)] {
            for (fx, fy) in [(freq, 0.0), (0.0, freq)] {
                let s = spectral_summary(&wave(w, h, fx, fy), w, h).unwrap();
                let share = [s.low, s.mid, s.high][expected];
                assert!(share > 0.99, "fx={fx} fy={fy}: {s:?}");
                assert!((s.low + s.mid + s.high - 1.0).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_flat_image_has_no_spectrum() {
        assert_eq!(spectral_summary(&[0.7; 64], 8, 8), None);
        assert_eq!(spectral_summary(&[], 0, 0), None);
    }

    #[test]
    fn transparent_pixels_count_as_white() {
        let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]));
        assert_eq!(luma_over_white(&img.into()), [1.0]);
    }
}
