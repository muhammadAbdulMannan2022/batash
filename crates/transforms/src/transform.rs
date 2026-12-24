//! Repeatable image changes with an explicit strength.
//!
//! Everything works on 8-bit pixels. Transparent images keep their alpha
//! channel unless the output format has none.

use std::{borrow::Cow, fmt, str::FromStr};

use image::{
    DynamicImage, GenericImageView, Rgb, RgbImage, Rgba, Rgba32FImage,
    imageops::{self, FilterType},
};
use rand_chacha::{
    ChaCha8Rng,
    rand_core::{Rng, SeedableRng},
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A change and its strength, written like `jpeg:75` or `blur:1.5`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub enum Transform {
    /// Adds an independent whole number in `-N..=N` to every colour channel.
    RgbJitter(u8),
    /// Lays random colour over the image with this opacity, `0..=1`. The
    /// image's own alpha is unchanged.
    AlphaNoise(f64),
    /// Random colour that is strongest along edges, where it is hardest to see.
    /// The value is the highest opacity, `0..=1`; see [`edge_noise`].
    EdgeNoise(f64),
    /// Gaussian blur with this sigma, in pixels.
    Blur(f64),
    /// Lossy JPEG with 4:2:0 colour, at this quality. Transparency becomes white.
    Jpeg(u8),
    /// Lossy WebP at this quality.
    Webp(u8),
    /// Scales both sides by this factor.
    Resize(f64),
    /// Removes this fraction of the width and height, keeping the centre.
    Crop(f64),
}

/// How a changed image was lined up with its original for comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityReference {
    /// Pixel by pixel.
    Direct,
    /// Against the same region of the original. This says nothing about the
    /// content that was cut away.
    SameCrop,
    /// After scaling back to the original size, which adds some blur itself.
    ScaledBack,
}

#[derive(Debug)]
pub struct Transformed {
    pub image: DynamicImage,
    /// The file as encoded, for transforms that are an encoding. `image` is
    /// what it decodes to.
    pub encoded: Option<Vec<u8>>,
}

#[derive(Debug, Error)]
pub enum TransformError {
    #[error("unknown transform {0:?}; expected NAME:VALUE, such as jpeg:75")]
    Unknown(String),
    #[error("{transform} is out of range: the value must be {expected}")]
    OutOfRange {
        transform: String,
        expected: &'static str,
    },
    #[error("{0} uses random numbers and needs a seed")]
    MissingSeed(Transform),
    #[error("the image is empty")]
    EmptyImage,
    #[error("JPEG encoding failed: {0}")]
    Jpeg(#[from] jpeg_encoder::EncodingError),
    #[error("WebP encoding failed: {0}")]
    Webp(String),
    #[error("could not decode the encoded image: {0}")]
    Decode(#[from] image::ImageError),
}

impl Transform {
    /// The part before the colon, such as `jpeg`.
    pub fn name(self) -> &'static str {
        match self {
            Self::RgbJitter(_) => "rgb-jitter",
            Self::AlphaNoise(_) => "alpha-noise",
            Self::EdgeNoise(_) => "edge-noise",
            Self::Blur(_) => "blur",
            Self::Jpeg(_) => "jpeg",
            Self::Webp(_) => "webp",
            Self::Resize(_) => "resize",
            Self::Crop(_) => "crop",
        }
    }

    /// A number that grows as the change gets stronger. It is comparable only
    /// between transforms of the same kind.
    pub fn severity(self) -> f64 {
        match self {
            Self::RgbJitter(n) => f64::from(n),
            Self::Jpeg(q) | Self::Webp(q) => -f64::from(q),
            Self::Resize(s) => s.ln().abs(),
            Self::AlphaNoise(v) | Self::EdgeNoise(v) | Self::Blur(v) | Self::Crop(v) => v,
        }
    }

    /// Whether [`apply`](Self::apply) needs a seed.
    pub fn is_random(self) -> bool {
        matches!(
            self,
            Self::RgbJitter(_) | Self::AlphaNoise(_) | Self::EdgeNoise(_)
        )
    }

    pub fn quality_reference(self) -> QualityReference {
        match self {
            Self::Resize(_) => QualityReference::ScaledBack,
            Self::Crop(_) => QualityReference::SameCrop,
            _ => QualityReference::Direct,
        }
    }

    /// The size of the result for an image of this size.
    pub fn output_size(self, width: u32, height: u32) -> (u32, u32) {
        match self {
            Self::Resize(scale) => {
                let side = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
                (side(width), side(height))
            }
            Self::Crop(fraction) => {
                let (_, _, w, h) = crop_region(width, height, fraction);
                (w, h)
            }
            _ => (width, height),
        }
    }

    fn check(self) -> Result<(), TransformError> {
        let (valid, expected) = match self {
            Self::RgbJitter(n) => (n >= 1, "1 to 255"),
            Self::AlphaNoise(a) | Self::EdgeNoise(a) => (a > 0.0 && a <= 1.0, "above 0, up to 1"),
            Self::Blur(s) => (s > 0.0 && s <= 50.0, "above 0, up to 50"),
            Self::Jpeg(q) | Self::Webp(q) => ((1..=100).contains(&q), "1 to 100"),
            Self::Resize(s) => (s > 0.0 && s <= 4.0, "above 0, up to 4"),
            Self::Crop(f) => (f > 0.0 && f < 1.0, "between 0 and 1"),
        };
        if valid {
            Ok(())
        } else {
            Err(TransformError::OutOfRange {
                transform: self.to_string(),
                expected,
            })
        }
    }

    /// Returns a changed copy. The same input, transform and seed always give
    /// the same result; transforms without randomness ignore the seed.
    pub fn apply(
        self,
        image: &DynamicImage,
        seed: Option<u64>,
    ) -> Result<Transformed, TransformError> {
        self.check()?;
        if image.width() == 0 || image.height() == 0 {
            return Err(TransformError::EmptyImage);
        }
        let random = || {
            seed.map(ChaCha8Rng::seed_from_u64)
                .ok_or(TransformError::MissingSeed(self))
        };

        let (width, height) = image.dimensions();
        let image = match self {
            Self::RgbJitter(n) => {
                let (mut rng, n) = (random()?, i32::from(n));
                map_colour(image, |v| {
                    let offset = below(&mut rng, 2 * n as u32 + 1) as i32 - n;
                    (i32::from(v) + offset).clamp(0, 255) as u8
                })
            }
            Self::AlphaNoise(opacity) => {
                let mut rng = random()?;
                map_colour(image, |v| {
                    let noise = f64::from(below(&mut rng, 256));
                    (noise * opacity + f64::from(v) * (1.0 - opacity)).round() as u8
                })
            }
            Self::EdgeNoise(opacity) => edge_noise(image, opacity, &mut random()?),
            Self::Blur(sigma) => {
                premultiplied(image, |pixels| imageops::blur(pixels, sigma as f32))
            }
            Self::Resize(_) => {
                let (w, h) = self.output_size(width, height);
                resize(image, w, h)
            }
            Self::Crop(fraction) => {
                let (x, y, w, h) = crop_region(width, height, fraction);
                to_8bit(image).crop_imm(x, y, w, h)
            }
            Self::Jpeg(quality) => return decoded(encode_jpeg(image, quality)?),
            Self::Webp(quality) => return decoded(encode_webp(image, quality)?),
        };
        Ok(Transformed {
            image,
            encoded: None,
        })
    }

    /// Lines up an original and its changed copy so that they have the same
    /// size and can be compared. See [`quality_reference`](Self::quality_reference).
    pub fn align<'a>(
        self,
        original: &'a DynamicImage,
        changed: &'a DynamicImage,
    ) -> (Cow<'a, DynamicImage>, Cow<'a, DynamicImage>) {
        let (width, height) = original.dimensions();
        match self {
            Self::Crop(fraction) => {
                let (x, y, w, h) = crop_region(width, height, fraction);
                (
                    Cow::Owned(original.crop_imm(x, y, w, h)),
                    Cow::Borrowed(changed),
                )
            }
            Self::Resize(_) => (
                Cow::Borrowed(original),
                Cow::Owned(resize(changed, width, height)),
            ),
            _ => (Cow::Borrowed(original), Cow::Borrowed(changed)),
        }
    }
}

impl fmt::Display for Transform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.name())?;
        match self {
            Self::RgbJitter(v) | Self::Jpeg(v) | Self::Webp(v) => write!(f, "{v}"),
            Self::AlphaNoise(v)
            | Self::EdgeNoise(v)
            | Self::Blur(v)
            | Self::Resize(v)
            | Self::Crop(v) => {
                write!(f, "{v}")
            }
        }
    }
}

impl TryFrom<String> for Transform {
    type Error = TransformError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl FromStr for Transform {
    type Err = TransformError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let unknown = || TransformError::Unknown(text.to_owned());
        let (name, value) = text.split_once(':').ok_or_else(unknown)?;
        let whole = || value.parse::<u8>().map_err(|_| unknown());
        let real = || value.parse::<f64>().map_err(|_| unknown());
        let transform = match name {
            "rgb-jitter" => Self::RgbJitter(whole()?),
            "alpha-noise" => Self::AlphaNoise(real()?),
            "edge-noise" => Self::EdgeNoise(real()?),
            "blur" => Self::Blur(real()?),
            "jpeg" => Self::Jpeg(whole()?),
            "webp" => Self::Webp(whole()?),
            "resize" => Self::Resize(real()?),
            "crop" => Self::Crop(real()?),
            _ => return Err(unknown()),
        };
        transform.check()?;
        Ok(transform)
    }
}

/// The image as it looks on a white page, without an alpha channel.
pub fn flatten(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let source = image.to_rgba8();
    RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let [r, g, b, a] = source.get_pixel(x, y).0.map(u32::from);
        Rgb([r, g, b].map(|c| ((c * a + 255 * (255 - a) + 127) / 255) as u8))
    })
}

/// An unbiased-enough number in `0..limit`: the error is below `limit / 2^32`.
/// Written out here so that a library update cannot change recorded results.
fn below(rng: &mut impl Rng, limit: u32) -> u32 {
    ((u64::from(rng.next_u32()) * u64::from(limit)) >> 32) as u32
}

fn to_8bit(image: &DynamicImage) -> DynamicImage {
    if image.color().has_alpha() {
        image.to_rgba8().into()
    } else {
        image.to_rgb8().into()
    }
}

/// Changes R, G and B values in reading order and leaves alpha alone.
fn map_colour(image: &DynamicImage, mut change: impl FnMut(u8) -> u8) -> DynamicImage {
    let mut image = to_8bit(image);
    match &mut image {
        DynamicImage::ImageRgb8(pixels) => pixels.iter_mut().for_each(|v| *v = change(*v)),
        DynamicImage::ImageRgba8(pixels) => {
            for pixel in pixels.pixels_mut() {
                for v in &mut pixel.0[..3] {
                    *v = change(*v);
                }
            }
        }
        _ => unreachable!("to_8bit returns only RGB and RGBA"),
    }
    image
}

/// Blends in random colour, with an opacity that follows the image's edges.
///
/// Each pixel gets a random opacity between a fifth of `strongest` and all of
/// it, plus a shift of up to two steps per channel. Both are scaled by how strong
/// the edge is there, and flat areas keep a tenth of the effect.
fn edge_noise(image: &DynamicImage, strongest: f64, rng: &mut impl Rng) -> DynamicImage {
    const WEAKEST: f64 = 0.2;
    const FLAT_AREAS: f64 = 0.1;
    const SHIFT: f64 = 2.0;
    let mut unit = || f64::from(rng.next_u32()) / f64::from(u32::MAX);

    let edges = edge_strength(&flatten(image));
    let mut image = to_8bit(image);
    let mut change = |colour: &mut [u8], edge: f64| {
        let weight = FLAT_AREAS + (1.0 - FLAT_AREAS) * edge;
        let opacity = strongest * (WEAKEST + (1.0 - WEAKEST) * unit()) * weight;
        for v in colour {
            let shifted = f64::from(*v) + SHIFT * weight * (2.0 * unit() - 1.0);
            let blended = shifted * (1.0 - opacity) + 255.0 * unit() * opacity;
            *v = blended.round().clamp(0.0, 255.0) as u8;
        }
    };
    match &mut image {
        DynamicImage::ImageRgb8(pixels) => {
            for (pixel, edge) in pixels.pixels_mut().zip(edges) {
                change(&mut pixel.0, edge);
            }
        }
        DynamicImage::ImageRgba8(pixels) => {
            for (pixel, edge) in pixels.pixels_mut().zip(edges) {
                change(&mut pixel.0[..3], edge);
            }
        }
        _ => unreachable!("to_8bit returns only RGB and RGBA"),
    }
    image
}

/// Sobel edge strength of the brightness, in reading order. A step of a tenth
/// of the brightness range or more counts as a full edge, 1.
fn edge_strength(image: &RgbImage) -> Vec<f64> {
    const FULL_EDGE: f64 = 0.4; // what Sobel returns for a step of 0.1
    let (width, height) = image.dimensions();
    let luma: Vec<f64> = image
        .pixels()
        .map(|p| {
            let [r, g, b] = p.0.map(f64::from);
            (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
        })
        .collect();
    let mut out = Vec::with_capacity(luma.len());
    for y in 0..height {
        for x in 0..width {
            // Pixels outside the image repeat the nearest one inside.
            let at = |dx: i64, dy: i64| {
                let x = (i64::from(x) + dx).clamp(0, i64::from(width) - 1) as usize;
                let y = (i64::from(y) + dy).clamp(0, i64::from(height) - 1) as usize;
                luma[y * width as usize + x]
            };
            let across =
                at(1, -1) + 2.0 * at(1, 0) + at(1, 1) - at(-1, -1) - 2.0 * at(-1, 0) - at(-1, 1);
            let down =
                at(-1, 1) + 2.0 * at(0, 1) + at(1, 1) - at(-1, -1) - 2.0 * at(0, -1) - at(1, -1);
            out.push((across.hypot(down) / FULL_EDGE).min(1.0));
        }
    }
    out
}

/// Runs a filter that mixes neighbouring pixels with colour weighted by alpha,
/// so that the hidden colour of transparent pixels does not leak out.
fn premultiplied(
    image: &DynamicImage,
    filter: impl FnOnce(&Rgba32FImage) -> Rgba32FImage,
) -> DynamicImage {
    // Sharp filters overshoot at edges and the image crate clips values at 1.
    // Clipping alpha but not colour would brighten the edge, so leave headroom.
    const HEADROOM: f32 = 0.5;
    let mut pixels = image.to_rgba32f();
    for Rgba([r, g, b, a]) in pixels.pixels_mut() {
        *a *= HEADROOM;
        for c in [r, g, b] {
            *c *= *a;
        }
    }
    let mut out = filter(&pixels);
    for Rgba([r, g, b, a]) in out.pixels_mut() {
        for c in [r, g, b] {
            *c = if *a > 0.0 { *c / *a } else { 0.0 };
        }
        *a /= HEADROOM;
    }
    let has_alpha = image.color().has_alpha();
    let out = DynamicImage::from(out);
    if has_alpha {
        out.to_rgba8().into()
    } else {
        out.to_rgb8().into()
    }
}

fn resize(image: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    premultiplied(image, |pixels| {
        imageops::resize(pixels, width, height, FilterType::Lanczos3)
    })
}

/// Left, top, width and height of the centre region that a crop keeps.
fn crop_region(width: u32, height: u32, fraction: f64) -> (u32, u32, u32, u32) {
    let keep = |v: u32| ((f64::from(v) * (1.0 - fraction)).round() as u32).clamp(1, v);
    let (w, h) = (keep(width), keep(height));
    ((width - w) / 2, (height - h) / 2, w, h)
}

fn encode_jpeg(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, TransformError> {
    let pixels = flatten(image);
    let side = |v: u32| {
        u16::try_from(v).map_err(|_| {
            jpeg_encoder::EncodingError::Write("a side is longer than 65535 pixels".into())
        })
    };
    let (width, height) = (side(pixels.width())?, side(pixels.height())?);
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    encoder.encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)?;
    Ok(out)
}

fn encode_webp(image: &DynamicImage, quality: u8) -> Result<Vec<u8>, TransformError> {
    let image = to_8bit(image);
    let (width, height, bytes) = (image.width(), image.height(), image.as_bytes());
    let encoder = if image.color().has_alpha() {
        webp::Encoder::from_rgba(bytes, width, height)
    } else {
        webp::Encoder::from_rgb(bytes, width, height)
    };
    let encoded = encoder
        .encode_simple(false, f32::from(quality))
        .map_err(|e| TransformError::Webp(format!("{e:?}")))?;
    Ok(encoded.to_vec())
}

fn decoded(encoded: Vec<u8>) -> Result<Transformed, TransformError> {
    let image = crate::decode(&encoded)?;
    Ok(Transformed {
        image,
        encoded: Some(encoded),
    })
}
