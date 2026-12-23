use exif::{In, Reader, Tag};
use serde::Serialize;

/// The EXIF facts that matter for privacy and for displaying the image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExifSummary {
    pub field_count: usize,
    pub has_gps: bool,
    pub has_thumbnail: bool,
    /// 1 means upright. Other values ask the viewer to rotate or mirror.
    pub orientation: Option<u32>,
    pub software: Option<String>,
    pub camera: Option<String>,
}

/// Summarises an EXIF payload, or returns `None` if it cannot be parsed.
pub fn exif_summary(payload: &[u8]) -> Option<ExifSummary> {
    // JPEG, and some WebP writers, put this prefix before the TIFF data.
    let tiff = payload.strip_prefix(b"Exif\0\0").unwrap_or(payload);
    let exif = Reader::new().read_raw(tiff.to_vec()).ok()?;
    let text = |tag| {
        exif.get_field(tag, In::PRIMARY)
            .map(|f| f.display_value().to_string().trim_matches('"').to_owned())
    };
    Some(ExifSummary {
        field_count: exif.fields().count(),
        has_gps: exif.fields().any(|f| f.tag.context() == exif::Context::Gps),
        has_thumbnail: exif
            .get_field(Tag::JPEGInterchangeFormat, In::THUMBNAIL)
            .is_some(),
        orientation: exif
            .get_field(Tag::Orientation, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0)),
        software: text(Tag::Software),
        camera: text(Tag::Model),
    })
}
