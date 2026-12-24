use std::{
    io::{self, Cursor, Write},
    path::Path,
};

use thiserror::Error;

use crate::{Format, Part, PartKind, ScanError, decode, exif_summary, scan};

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
/// checked before it is returned; see [`verify`]. That decodes the picture, so
/// check the dimensions first when the file comes from a stranger.
pub fn strip_bytes(source: &[u8]) -> Result<StripOutcome, StripError> {
    strip_where(source, |part| part.kind.is_metadata())
}

/// Like [`strip_bytes`], but removes only the metadata that `remove` picks. It
/// is asked once about every part, in file order. Parts needed to show the
/// picture stay, whatever it answers.
pub fn strip_where(
    source: &[u8],
    mut remove: impl FnMut(&Part) -> bool,
) -> Result<StripOutcome, StripError> {
    let (format, parts) = scan(source)?;
    let mut bytes = Vec::with_capacity(source.len());
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    let mut vp8x_flags = None;

    for part in parts {
        if remove(&part) && part.kind.is_metadata() {
            removed.push(part);
            continue;
        }
        if part.label == "VP8X" && !part.payload.is_empty() {
            vp8x_flags = Some(bytes.len() + 8);
        }
        kept.push((part.kind, part.range.len()));
        bytes.extend_from_slice(&source[part.range]);
    }

    if format == Format::Webp {
        // Data attached after the picture is outside the size in the header.
        let attached: usize = kept
            .iter()
            .filter(|(kind, _)| *kind == PartKind::Trailing)
            .map(|(_, len)| len)
            .sum();
        let body_end = bytes.len() - attached;
        let riff_size = u32::try_from(body_end - 8).expect("shorter than a valid RIFF source");
        bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
        if let Some(at) = vp8x_flags {
            for (kind, flag) in [(PartKind::Exif, 0x08), (PartKind::Xmp, 0x04)] {
                if !kept.iter().any(|(k, _)| *k == kind) {
                    bytes[at] &= !flag;
                }
            }
        }
    }

    verify(source, &bytes, &kept)?;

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
fn verify(source: &[u8], stripped: &[u8], kept: &[(PartKind, usize)]) -> Result<(), StripError> {
    let fail = |message: String| Err(StripError::Verification(message));

    let found: Vec<_> = scan(stripped)?
        .1
        .iter()
        .map(|p| (p.kind, p.range.len()))
        .collect();
    if found != kept {
        return fail("the copy does not contain exactly the parts that were kept".into());
    }
    if !kept.iter().any(|(kind, _)| kind.is_metadata()) {
        search_for_leftovers(stripped)?;
    }
    if decode(source)? != decode(stripped)? {
        return fail("decoded pixels changed".into());
    }
    Ok(())
}

fn search_for_leftovers(stripped: &[u8]) -> Result<(), StripError> {
    let fail = |message: String| Err(StripError::Verification(message));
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
    let mut builder = tempfile::Builder::new();
    // Temporary files are private by default. Results get the usual permissions,
    // so that other programs, such as a web server, can read them.
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut file = builder.tempfile_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
