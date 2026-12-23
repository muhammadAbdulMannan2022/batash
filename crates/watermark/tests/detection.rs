use batash_metrics::{Plane, compare};
use batash_watermark::{DEFAULT_STRENGTH, Detector, embed};
use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage};

const KEY: u64 = 42;
/// The `detect` command's default threshold.
const THRESHOLD: f64 = 5.0;

/// Smooth shading, coarse blobs, fine noise, sharp text-like bars, and dark.
fn pictures() -> Vec<(&'static str, DynamicImage)> {
    let hash = |x: u32, y: u32| (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) % 251;
    let make = |f: &dyn Fn(u32, u32) -> u32| {
        DynamicImage::from(RgbImage::from_fn(259, 197, |x, y| {
            let v = f(x, y).min(255) as u8;
            Rgb([v, v / 2 + 60, 255 - v])
        }))
    };
    vec![
        ("gradient", make(&|x, y| (x + y) / 2)),
        ("blobs", make(&|x, y| hash(x / 20, y / 20))),
        ("noise", make(&hash)),
        (
            "bars",
            make(&|x, y| 255 * u32::from(x % 7 < 3 && y % 24 < 14)),
        ),
        ("dark", make(&|x, _| x / 40)),
    ]
}

fn score(image: &DynamicImage, key: u64) -> f64 {
    Detector::new(&Plane::luma(image)).score(key)
}

#[test]
fn only_the_embedded_key_is_detected() {
    for (name, clean) in pictures() {
        let marked = embed(&clean, KEY, DEFAULT_STRENGTH);
        // Full-range noise is the hardest case: theory predicts about 6 there.
        let found = score(&marked, KEY);
        assert!(found > THRESHOLD, "{name}: {found}");
        assert!(score(&clean, KEY).abs() < THRESHOLD, "{name}");
        assert!(score(&marked, KEY + 1).abs() < THRESHOLD, "{name}");
        assert!(compare(&clean, &marked).unwrap().psnr > 45.0, "{name}");
    }
}

#[test]
fn wrong_keys_score_like_a_standard_normal() {
    for (name, clean) in pictures() {
        let detector = Detector::new(&Plane::luma(&clean));
        let n = 4000;
        let scores: Vec<f64> = (0..n).map(|k| detector.score(k)).collect();
        let mean = scores.iter().sum::<f64>() / n as f64;
        let variance = scores.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / n as f64;
        // Both limits are over four standard errors wide.
        assert!(mean.abs() < 0.07, "{name}: mean {mean}");
        assert!((variance - 1.0).abs() < 0.1, "{name}: variance {variance}");
    }
}

#[test]
fn embedding_is_repeatable_and_keeps_alpha() {
    let image = DynamicImage::from(RgbaImage::from_fn(40, 40, |x, y| {
        Rgba([90, 120, 150, (x * 6 + y) as u8])
    }));
    let marked = embed(&image, KEY, DEFAULT_STRENGTH);
    assert_eq!(marked, embed(&image, KEY, DEFAULT_STRENGTH));
    assert_ne!(marked, image);
    let alpha = |i: &DynamicImage| i.to_rgba8().pixels().map(|p| p.0[3]).collect::<Vec<_>>();
    assert_eq!(alpha(&marked), alpha(&image));
}

#[test]
fn images_with_nothing_to_measure_score_zero() {
    assert_eq!(score(&RgbImage::new(7, 50).into(), KEY), 0.0);
    assert_eq!(score(&RgbImage::new(64, 64).into(), KEY), 0.0);
}
