use image::DynamicImage;

/// A row-major grid of brightness values in `0..=1`.
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    width: usize,
    height: usize,
    data: Vec<f64>,
}

impl Plane {
    /// # Panics
    /// If `data.len() != width * height`.
    pub fn new(width: usize, height: usize, data: Vec<f64>) -> Self {
        assert_eq!(data.len(), width * height, "plane size mismatch");
        Self {
            width,
            height,
            data,
        }
    }

    /// Gamma-encoded BT.601 luma, with transparency composited on white.
    pub fn luma(image: &DynamicImage) -> Self {
        let data = image
            .to_rgba16()
            .pixels()
            .map(|p| {
                let [r, g, b] = over_white(p.0);
                0.299 * r + 0.587 * g + 0.114 * b
            })
            .collect();
        Self::new(image.width() as usize, image.height() as usize, data)
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn data(&self) -> &[f64] {
        &self.data
    }
}

/// Colour in `0..=1` as it appears on a white page.
pub(crate) fn over_white(rgba: [u16; 4]) -> [f64; 3] {
    let [r, g, b, a] = rgba.map(|v| f64::from(v) / 65535.0);
    [r, g, b].map(|c| c * a + (1.0 - a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_pixels_count_as_white() {
        let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]));
        assert!((Plane::luma(&img.into()).data()[0] - 1.0).abs() < 1e-12);
    }
}
