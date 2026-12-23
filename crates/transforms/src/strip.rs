use std::{
    io::{self, Cursor, Write},
    path::Path,
};

use image::ImageReader;
use thiserror::Error;

use crate::{Format, Part, PartKind, ScanError, exif_summary, scan};

#[derive(Debug, Error)]
pub enum StripError {
    #[error(transparent)]
    Scan(#[from] ScanError),
    #[error("could not decode the image to verify it: {0}")]
    Decode(#[from] image::ImageError),
    #[error("verification failed, nothing was written: {0}")]
    Verification(String),
}

#[derive(Debug)]
pub struct StripOutcome {
    pub bytes: Vec<u8>,
    pub removed: Vec<Part>,
    /// The removed EXIF asked viewers to rotate or mirror the image, so the
    /// stripped copy will be displayed differently.
    pub lost_orientation: Option<u32>,
}

/// Removes metadata by copying every other byte range unchanged.
///
/// Pixels are not re-encoded and the colour profile is kept. The result is
/// checked before it is returned; see [`verify`].
pub fn strip_bytes(source: &[u8]) -> Result<StripOutcome, StripError> {
    let (format, parts) = scan(source)?;
    let mut bytes = Vec::with_capacity(source.len());
    let mut removed = Vec::new();
    let mut vp8x_flags = None;

    for part in parts {
        if part.kind.is_metadata() {
            removed.push(part);
            continue;
        }
        if part.label == "VP8X" && !part.payload.is_empty() {
            vp8x_flags = Some(bytes.len() + 8);
        }
        bytes.extend_from_slice(&source[part.range]);
    }

    if format == Format::Webp {
        let riff_size = u32::try_from(bytes.len() - 8).expect("shorter than a valid RIFF source");
        bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
        if let Some(at) = vp8x_flags {
            bytes[at] &= !(0x08 | 0x04); // EXIF present, XMP present
        }
    }

    verify(source, &bytes)?;

    let lost_orientation = removed
        .iter()
        .filter(|p| p.kind == PartKind::Exif)
        .filter_map(|p| exif_summary(&source[p.payload.clone()])?.orientation)
        .find(|o| *o != 1);
    Ok(StripOutcome {
        bytes,
        removed,
        lost_orientation,
    })
}

/// Checks a stripped copy without relying only on the scanner that produced it:
/// a separate EXIF reader, a raw signature search, and a full pixel comparison.
fn verify(source: &[u8], stripped: &[u8]) -> Result<(), StripError> {
    let fail = |message: String| Err(StripError::Verification(message));

    if let Some(part) = scan(stripped)?.1.iter().find(|p| p.kind.is_metadata()) {
        return fail(format!("{} is still present", part.kind));
    }
    if exif::Reader::new()
        .read_from_container(&mut Cursor::new(stripped))
        .is_ok()
    {
        return fail("an EXIF reader still finds EXIF".into());
    }
    for signature in [
        b"jumdc2pa".as_slice(),
        b"http://ns.adobe.com/xap/",
        b"<x:xmpmeta",
    ] {
        if stripped.windows(signature.len()).any(|w| w == signature) {
            let name = String::from_utf8_lossy(signature);
            return fail(format!("the signature {name:?} is still present"));
        }
    }

    let decode = |bytes| -> Result<_, StripError> {
        Ok(ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(image::ImageError::IoError)?
            .decode()?)
    };
    if decode(source)? != decode(stripped)? {
        return fail("decoded pixels changed".into());
    }
    Ok(())
}

/// Writes `bytes` to `path`, failing if anything already exists there.
///
/// The file appears under its final name only once it is complete.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
