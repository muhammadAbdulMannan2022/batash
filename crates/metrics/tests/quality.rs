//! Expected values come from scikit-image 0.26.0 (PSNR, SSIM) and
//! pytorch-msssim 1.0.0 with a 64-bit window (MS-SSIM). Run `reference.py` to print them again.

use batash_metrics::{Quality, compare};
use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage};

const W: u32 = 208;
const H: u32 = 176;

fn picture(change: impl Fn(i64, i64, i64) -> i64) -> DynamicImage {
    RgbImage::from_fn(W, H, |px, py| {
        let (x, y) = (i64::from(px), i64::from(py));
        let max = i64::from(W + H - 2);
        Rgb([
            (x * x + 3 * y * y) / 256 % 256,
            (x + y) * 255 / max,
            17 * ((x / 8 + y / 8) % 12),
        ]
        .map(|v| change(v, x, y).clamp(0, 255) as u8))
    })
    .into()
}

fn original() -> DynamicImage {
    picture(|v, _, _| v)
}

fn noisy(n: i64) -> DynamicImage {
    picture(|v, x, y| v + (x * 31 + y * 17) % (2 * n + 1) - n)
}

fn assert_quality(q: Quality, psnr: f64, ssim: f64, ms_ssim: f64) {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(
        close(q.psnr, psnr) && close(q.ssim.unwrap(), ssim) && close(q.ms_ssim.unwrap(), ms_ssim),
        "{q:?}"
    );
}

#[test]
fn matches_the_reference_libraries() {
    let quality = |other: DynamicImage| compare(&original(), &other).unwrap();
    let shaded = picture(|v, _, _| v * 3 / 4 + 20);
    assert_quality(quality(noisy(3)), 42.1819536222, 0.9518273093, 0.9961465257);
    assert_quality(
        quality(noisy(40)),
        20.9922724509,
        0.1549055468,
        0.8103833981,
    );
    assert_quality(quality(shaded), 23.3524872849, 0.9819583903, 0.9725366120);
}

#[test]
fn identical_images_score_perfectly() {
    let q = compare(&original(), &original()).unwrap();
    assert!(q.identical && q.psnr == f64::INFINITY);
    assert!((q.ssim.unwrap() - 1.0).abs() < 1e-12);
    assert!((q.ms_ssim.unwrap() - 1.0).abs() < 1e-12);
    assert_eq!(q.hf_energy_delta, 0.0);
}

#[test]
fn noise_adds_high_frequency_energy_and_blur_removes_it() {
    let delta = |a: &DynamicImage, b: &DynamicImage| compare(a, b).unwrap().hf_energy_delta;
    assert!(delta(&original(), &noisy(20)) > 0.001);
    assert!(delta(&noisy(20), &noisy(20).blur(2.0)) < -0.001);
}

#[test]
fn psnr_sees_colour_changes_that_keep_brightness() {
    let flat = |rgb| DynamicImage::from(RgbImage::from_pixel(16, 16, Rgb(rgb)));
    // Luma stays within a rounding step while red and blue move a lot.
    let q = compare(&flat([100, 100, 100]), &flat([119, 100, 50])).unwrap();
    assert!(q.ssim.unwrap() > 0.999);
    assert!(q.psnr < 20.0);
}

#[test]
fn colour_under_full_transparency_is_ignored() {
    let clear = |v| DynamicImage::from(RgbaImage::from_pixel(16, 16, Rgba([v, v, v, 0])));
    assert!(compare(&clear(0), &clear(255)).unwrap().identical);
}

#[test]
fn small_and_mismatched_sizes_are_reported() {
    let blank = |w, h| DynamicImage::from(RgbImage::new(w, h));
    let scores = |w, h| {
        let q = compare(&blank(w, h), &blank(w, h)).unwrap();
        (q.ssim.is_some(), q.ms_ssim.is_some())
    };
    assert_eq!(scores(10, 300), (false, false));
    assert_eq!(scores(11, 11), (true, false));
    assert_eq!(scores(175, 300), (true, false));
    assert_eq!(scores(176, 301), (true, true));
    assert!(compare(&blank(20, 20), &blank(20, 21)).is_err());
}
