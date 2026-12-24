use std::io::Cursor;

use image::{DynamicImage, ImageReader, ImageResult, Limits};

/// Decodes a picture of any size.
///
/// Memory use is tied to the claimed dimensions, so compressed extras such as a
/// colour profile cannot expand without bound. The dimensions themselves are
/// not limited: check them first when the file comes from a stranger.
pub fn decode(bytes: &[u8]) -> ImageResult<DynamicImage> {
    let reader = || ImageReader::new(Cursor::new(bytes)).with_guessed_format();
    let (width, height) = reader()?.into_dimensions()?;
    let mut limits = Limits::default();
    // No supported format needs more than 16 bytes per pixel.
    let pixels = u64::from(width) * u64::from(height) * 16;
    limits.max_alloc = Some(pixels + 256 * 1024 * 1024);
    let mut reader = reader()?;
    reader.limits(limits);
    reader.decode()
}
