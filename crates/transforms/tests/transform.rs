use batash_transforms::{QualityReference, Transform, TransformError, flatten, scan};
use image::{DynamicImage, GenericImageView, Rgb, RgbImage, Rgba, RgbaImage};

const ALL: [&str; 8] = [
    "rgb-jitter:4",
    "alpha-noise:0.05",
    "edge-noise:0.2",
    "blur:1.5",
    "jpeg:75",
    "webp:75",
    "resize:0.75",
    "crop:0.1",
];

fn parse(text: &str) -> Transform {
    text.parse().unwrap()
}

fn apply(text: &str, image: &DynamicImage) -> DynamicImage {
    parse(text).apply(image, Some(7)).unwrap().image
}

fn photo() -> DynamicImage {
    RgbImage::from_fn(120, 90, |x, y| {
        Rgb([
            (x * 2) as u8,
            (y * 2 + x % 5 * 8) as u8,
            (x * y % 256) as u8,
        ])
    })
    .into()
}

/// Left half opaque grey, right half fully transparent with hidden red.
fn half_transparent() -> DynamicImage {
    RgbaImage::from_fn(64, 32, |x, _| {
        if x < 32 {
            Rgba([100, 100, 100, 255])
        } else {
            Rgba([255, 0, 0, 0])
        }
    })
    .into()
}

#[test]
fn every_transform_repeats_exactly_and_changes_the_image() {
    for text in ALL {
        let run = || parse(text).apply(&photo(), Some(7)).unwrap();
        let (first, second) = (run(), run());
        assert_eq!(first.image, second.image, "{text}");
        assert_eq!(first.encoded, second.encoded, "{text}");
        assert_ne!(first.image, photo(), "{text}");
    }
}

#[test]
fn random_transforms_need_a_seed_and_obey_it() {
    for text in ALL {
        let t = parse(text);
        let unseeded = t.apply(&photo(), None);
        let differs =
            t.apply(&photo(), Some(1)).unwrap().image != t.apply(&photo(), Some(2)).unwrap().image;
        assert_eq!(differs, t.is_random(), "{text}");
        assert_eq!(
            matches!(unseeded, Err(TransformError::MissingSeed(_))),
            t.is_random(),
            "{text}"
        );
    }
}

#[test]
fn jitter_covers_its_whole_range_evenly() {
    let grey = DynamicImage::from(RgbImage::from_pixel(200, 200, Rgb([128; 3])));
    let mut counts = [0_u32; 256];
    for v in apply("rgb-jitter:3", &grey).as_bytes() {
        counts[usize::from(*v)] += 1;
    }
    let used: Vec<_> = (0..256).filter(|v| counts[*v] > 0).collect();
    assert_eq!(used, (125..=131).collect::<Vec<_>>());
    // 120,000 draws over 7 values: 17,143 each, standard deviation 121.
    assert!(counts[125..=131].iter().all(|c| c.abs_diff(17_143) < 700));
}

#[test]
fn the_random_sequence_is_pinned() {
    // Fails if a dependency update would silently change recorded experiments.
    let grey = DynamicImage::from(RgbImage::from_pixel(4, 1, Rgb([100; 3])));
    assert_eq!(apply("rgb-jitter:50", &grey).as_bytes(), PINNED);
}
const PINNED: [u8; 12] = [64, 65, 68, 66, 77, 121, 53, 123, 57, 110, 131, 86];

#[test]
fn noise_opacity_limits_the_change() {
    let grey = DynamicImage::from(RgbImage::from_pixel(100, 100, Rgb([200; 3])));
    let out = apply("alpha-noise:0.1", &grey);
    let (min, max) = (out.as_bytes().iter().min(), out.as_bytes().iter().max());
    assert_eq!((min, max), (Some(&180), Some(&206))); // 200 * 0.9 + 0..=25.5
}

#[test]
fn alpha_is_kept_and_hidden_colour_does_not_leak() {
    let source = half_transparent();
    for text in ALL {
        let out = apply(text, &source);
        assert_eq!(out.color().has_alpha(), text != "jpeg:75", "{text}");
        if text.contains("noise") || text.contains("jitter") {
            let alpha = |i: &DynamicImage| i.to_rgba8().pixels().map(|p| p[3]).collect::<Vec<_>>();
            assert_eq!(alpha(&out), alpha(&source), "{text}");
        }
    }
    for text in ["blur:2", "resize:0.7"] {
        for p in apply(text, &source)
            .to_rgba8()
            .pixels()
            .filter(|p| p[3] > 8)
        {
            assert!(
                p[0].abs_diff(100) <= 4 && p[1].abs_diff(100) <= 4,
                "{text}: {p:?}"
            );
        }
    }
    let flat = flatten(&source);
    assert_eq!(
        (flat[(0, 0)], flat[(63, 0)]),
        (Rgb([100; 3]), Rgb([255; 3]))
    );
}

#[test]
fn encoders_produce_real_lossy_files() {
    let size = |text: &str| {
        let out = parse(text).apply(&photo(), None).unwrap();
        out.encoded.unwrap().len()
    };
    assert!(size("jpeg:30") < size("jpeg:90"));
    assert!(size("webp:30") < size("webp:90"));

    let webp = parse("webp:75")
        .apply(&photo(), None)
        .unwrap()
        .encoded
        .unwrap();
    assert!(scan(&webp).unwrap().1.iter().any(|p| p.label == "VP8"));

    let jpeg = parse("jpeg:75")
        .apply(&photo(), None)
        .unwrap()
        .encoded
        .unwrap();
    let parts = scan(&jpeg).unwrap().1;
    let frame = parts.iter().find(|p| p.label == "C0").unwrap();
    // Luma has twice the resolution of colour on both axes, which is 4:2:0.
    assert_eq!(jpeg[frame.payload.start + 7], 0x22);
    assert_eq!(jpeg[frame.payload.start + 10], 0x11);
}

#[test]
fn geometry_lines_up_with_the_original() {
    let photo = photo();

    let crop = parse("crop:0.1");
    let out = crop.apply(&photo, None).unwrap().image;
    assert_eq!(out.dimensions(), (108, 81));
    assert_eq!(crop.quality_reference(), QualityReference::SameCrop);
    let (a, b) = crop.align(&photo, &out);
    assert_eq!(a, b);

    let resize = parse("resize:0.75");
    let out = resize.apply(&photo, None).unwrap().image;
    assert_eq!(out.dimensions(), (90, 68));
    let (a, b) = resize.align(&photo, &out);
    assert_eq!(a.dimensions(), b.dimensions());
}

#[test]
fn a_single_pixel_survives_everything() {
    let dot = DynamicImage::from(RgbImage::from_pixel(1, 1, Rgb([90; 3])));
    for text in ALL {
        assert_eq!(apply(text, &dot).dimensions(), (1, 1), "{text}");
    }
}

#[test]
fn names_round_trip_and_bad_values_are_rejected() {
    for text in ALL {
        assert_eq!(parse(text).to_string(), text);
    }
    for text in [
        "jpeg",
        "jpeg:0",
        "jpeg:101",
        "jpeg:7.5",
        "webp:0",
        "rgb-jitter:0",
        "rgb-jitter:256",
        "alpha-noise:0",
        "alpha-noise:1.1",
        "blur:0",
        "blur:-1",
        "blur:NaN",
        "blur:inf",
        "resize:0",
        "resize:5",
        "crop:0",
        "crop:1",
        "sharpen:1",
    ] {
        assert!(text.parse::<Transform>().is_err(), "{text}");
    }
}

#[test]
fn edge_noise_gathers_at_edges() {
    // Two flat halves with one vertical edge between columns 31 and 32.
    let image = DynamicImage::from(RgbImage::from_fn(64, 64, |x, _| {
        Rgb([if x < 32 { 80 } else { 160 }; 3])
    }));
    let out = apply("edge-noise:0.3", &image).to_rgb8();
    let before = image.to_rgb8();
    let change = |columns: std::ops::Range<u32>| {
        let count = 3.0 * 64.0 * f64::from(columns.end - columns.start);
        let total: u32 = columns
            .flat_map(|x| (0..64).map(move |y| (x, y)))
            .flat_map(|at| (0..3).map(move |c| (at, c)))
            .map(|(at, c)| u32::from(out[at][c].abs_diff(before[at][c])))
            .sum();
        f64::from(total) / count
    };
    let (edge, flat) = (change(31..33), change(0..20));
    assert!(flat > 0.0 && edge > 5.0 * flat, "edge {edge}, flat {flat}");
}
