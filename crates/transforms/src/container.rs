//! Splits an image file into labelled byte ranges without decoding pixels.
//!
//! The ranges cover the whole file with no gaps or overlaps, so anything that
//! is not understood is still reported instead of being silently skipped.

use std::{collections::HashMap, fmt, ops::Range};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::hidden::identify;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Jpeg,
    Png,
    Webp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// Needed to decode or correctly display the image.
    Image,
    /// Colour profile. Kept when stripping, because removing it shifts colours.
    Icc,
    Exif,
    Xmp,
    /// JUMBF holding a C2PA manifest.
    C2pa,
    /// JUMBF holding something else.
    Jumbf,
    /// Photoshop resources, which is where IPTC fields live in a JPEG.
    Iptc,
    /// Index of further images appended to a JPEG.
    MultiPicture,
    Text,
    Timestamp,
    /// Not recognised, and not required for decoding.
    Unknown,
    /// Bytes after the end of the image.
    Trailing,
}

impl PartKind {
    pub fn is_metadata(self) -> bool {
        !matches!(self, Self::Image | Self::Icc)
    }
}

impl fmt::Display for PartKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Image => "image data",
            Self::Icc => "ICC profile",
            Self::Exif => "EXIF",
            Self::Xmp => "XMP",
            Self::C2pa => "C2PA manifest",
            Self::Jumbf => "JUMBF",
            Self::Iptc => "Photoshop/IPTC",
            Self::MultiPicture => "multi-picture index",
            Self::Text => "text",
            Self::Timestamp => "timestamp",
            Self::Unknown => "unknown",
            Self::Trailing => "trailing data",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// The container's own name for this part, such as `APP1` or `eXIf`.
    pub label: String,
    /// Whole part, including its header, checksum and padding.
    pub range: Range<usize>,
    /// Contents only.
    pub payload: Range<usize>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ScanError {
    /// Holds what the file looks like instead, if that is known.
    #[error("not a JPEG, PNG or WebP file{}", .0.map(|w| format!("; it looks like {w}")).unwrap_or_default())]
    UnsupportedFormat(Option<&'static str>),
    #[error("the file has more than {0} parts")]
    TooManyParts(usize),
    #[error("malformed {format:?} file at byte {offset}: {reason}")]
    Malformed {
        format: Format,
        offset: usize,
        reason: &'static str,
    },
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub fn scan(bytes: &[u8]) -> Result<(Format, Vec<Part>), ScanError> {
    scan_up_to(bytes, usize::MAX)
}

/// Like [`scan`], but gives up once a file has more than `limit` parts. A small
/// file can hold millions of empty ones, and describing them all takes memory.
pub fn scan_up_to(bytes: &[u8], limit: usize) -> Result<(Format, Vec<Part>), ScanError> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok((Format::Jpeg, scan_jpeg(bytes, limit)?))
    } else if bytes.starts_with(PNG_SIGNATURE) {
        Ok((Format::Png, scan_png(bytes, limit)?))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Ok((Format::Webp, scan_webp(bytes, limit)?))
    } else {
        Err(ScanError::UnsupportedFormat(identify(bytes)))
    }
}

/// Chunk names can come from strangers, and four bytes are enough to clear a
/// terminal, so control characters are replaced.
fn chunk_label(name: &[u8]) -> String {
    String::from_utf8_lossy(name)
        .trim_end_matches(' ')
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn push_trailing(parts: &mut Vec<Part>, from: usize, len: usize) {
    if from < len {
        parts.push(Part {
            kind: PartKind::Trailing,
            label: "trailing".into(),
            range: from..len,
            payload: from..len,
        });
    }
}

fn is_c2pa(jumbf: &[u8]) -> bool {
    // Superbox header (8 bytes), then a description box whose type starts "c2pa".
    jumbf.get(4..8) == Some(b"jumb") && jumbf.get(12..20) == Some(b"jumdc2pa")
}

fn jumbf_kind(jumbf: &[u8]) -> PartKind {
    if is_c2pa(jumbf) {
        PartKind::C2pa
    } else {
        PartKind::Jumbf
    }
}

fn scan_jpeg(b: &[u8], limit: usize) -> Result<Vec<Part>, ScanError> {
    let bad = |offset, reason| ScanError::Malformed {
        format: Format::Jpeg,
        offset,
        reason,
    };
    let image = |label: String, range: Range<usize>, payload| Part {
        kind: PartKind::Image,
        label,
        range,
        payload,
    };

    let mut parts = vec![image("SOI".into(), 0..2, 2..2)];
    // Large JUMBF boxes span several APP11 segments sharing an instance number;
    // only the first segment says what the box is.
    let mut jumbf_boxes: HashMap<[u8; 2], PartKind> = HashMap::new();
    let mut pos = 2;

    while pos < b.len() {
        if parts.len() >= limit {
            return Err(ScanError::TooManyParts(limit));
        }
        let start = pos;
        if b[pos] != 0xff {
            return Err(bad(pos, "expected a marker"));
        }
        while b.get(pos) == Some(&0xff) {
            pos += 1; // 0xff may be repeated as padding before a marker
        }
        let marker = *b.get(pos).ok_or_else(|| bad(start, "truncated marker"))?;
        pos += 1;

        match marker {
            0xd9 => {
                parts.push(image("EOI".into(), start..pos, pos..pos));
                push_trailing(&mut parts, pos, b.len());
                return Ok(parts);
            }
            0x01 | 0xd0..=0xd7 => {
                parts.push(image(format!("{marker:02X}"), start..pos, pos..pos));
                continue;
            }
            0x00 | 0xd8 => return Err(bad(start, "unexpected marker")),
            _ => {}
        }

        let len = b
            .get(pos..pos + 2)
            .map(|l| usize::from(u16::from_be_bytes([l[0], l[1]])))
            .filter(|l| *l >= 2)
            .ok_or_else(|| bad(start, "bad segment length"))?;
        let payload = pos + 2..pos + len;
        let data = b
            .get(payload.clone())
            .ok_or_else(|| bad(start, "segment runs past the end of the file"))?;
        pos += len;

        let (kind, label) = match marker {
            0xda => {
                // Entropy-coded data ends at the next real marker.
                while pos < b.len() {
                    let next = b.get(pos + 1).copied();
                    if b[pos] == 0xff && !matches!(next, None | Some(0x00 | 0xd0..=0xd7 | 0xff)) {
                        break;
                    }
                    pos += 1;
                }
                (PartKind::Image, "SOS".into())
            }
            0xfe => (PartKind::Text, "COM".into()),
            0xe0..=0xef => {
                let kind = match marker {
                    0xe0 if data.starts_with(b"JFIF\0") => PartKind::Image,
                    0xe1 if data.starts_with(b"Exif\0") => PartKind::Exif,
                    0xe1 if data.starts_with(b"http://ns.adobe.com/x") => PartKind::Xmp,
                    0xe2 if data.starts_with(b"ICC_PROFILE\0") => PartKind::Icc,
                    0xe2 if data.starts_with(b"MPF\0") => PartKind::MultiPicture,
                    0xeb if data.starts_with(b"JP") && data.len() >= 8 => {
                        let instance = [data[2], data[3]];
                        *jumbf_boxes
                            .entry(instance)
                            .or_insert_with(|| jumbf_kind(&data[8..]))
                    }
                    0xed if data.starts_with(b"Photoshop 3.0\0") => PartKind::Iptc,
                    // Tells decoders which colour transform was used.
                    0xee if data.starts_with(b"Adobe") => PartKind::Image,
                    _ => PartKind::Unknown,
                };
                (kind, format!("APP{}", marker - 0xe0))
            }
            _ => (PartKind::Image, format!("{marker:02X}")),
        };
        parts.push(Part {
            kind,
            label,
            range: start..pos,
            payload,
        });
    }
    // A missing end marker is common and decoders accept it.
    Ok(parts)
}

fn scan_png(b: &[u8], limit: usize) -> Result<Vec<Part>, ScanError> {
    let bad = |offset, reason| ScanError::Malformed {
        format: Format::Png,
        offset,
        reason,
    };
    let mut parts = vec![Part {
        kind: PartKind::Image,
        label: "signature".into(),
        range: 0..8,
        payload: 8..8,
    }];
    let mut pos = 8;

    while pos < b.len() {
        if parts.len() >= limit {
            return Err(ScanError::TooManyParts(limit));
        }
        let header = b
            .get(pos..pos + 8)
            .ok_or_else(|| bad(pos, "truncated chunk header"))?;
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let name = &header[4..8];
        let end = len
            .checked_add(pos + 12)
            .filter(|end| *end <= b.len())
            .ok_or_else(|| bad(pos, "chunk runs past the end of the file"))?;
        let payload = pos + 8..end - 4;
        let data = &b[payload.clone()];

        let kind = match name {
            b"iCCP" => PartKind::Icc,
            b"eXIf" => PartKind::Exif,
            b"caBX" => jumbf_kind(data),
            b"iTXt" if data.starts_with(b"XML:com.adobe.xmp\0") => PartKind::Xmp,
            b"tEXt" | b"zTXt" | b"iTXt" => PartKind::Text,
            b"tIME" => PartKind::Timestamp,
            // Colour, transparency, density and animation affect display.
            b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" | b"cICP" | b"mDCV" | b"cLLI" | b"sBIT"
            | b"bKGD" | b"hIST" | b"sPLT" | b"pHYs" | b"acTL" | b"fcTL" | b"fdAT" => {
                PartKind::Image
            }
            // An uppercase first letter marks a chunk as critical.
            _ if name[0].is_ascii_uppercase() => PartKind::Image,
            _ => PartKind::Unknown,
        };
        parts.push(Part {
            kind,
            label: chunk_label(name),
            range: pos..end,
            payload,
        });
        pos = end;
        if name == b"IEND" {
            push_trailing(&mut parts, pos, b.len());
            return Ok(parts);
        }
    }
    Err(bad(pos, "missing IEND chunk"))
}

fn scan_webp(b: &[u8], limit: usize) -> Result<Vec<Part>, ScanError> {
    let bad = |offset, reason| ScanError::Malformed {
        format: Format::Webp,
        offset,
        reason,
    };
    let size = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize;
    let body_end = size(4)
        .checked_add(8)
        .filter(|end| (12..=b.len()).contains(end))
        .ok_or_else(|| bad(4, "RIFF size does not fit the file"))?;

    let mut parts = vec![Part {
        kind: PartKind::Image,
        label: "RIFF".into(),
        range: 0..12,
        payload: 12..12,
    }];
    let mut pos = 12;

    while pos < body_end {
        if parts.len() >= limit {
            return Err(ScanError::TooManyParts(limit));
        }
        if pos + 8 > body_end {
            return Err(bad(pos, "truncated chunk header"));
        }
        let name = &b[pos..pos + 4];
        let payload_end = size(pos + 4)
            .checked_add(pos + 8)
            .filter(|end| *end <= body_end)
            .ok_or_else(|| bad(pos, "chunk runs past the end of the file"))?;
        let payload = pos + 8..payload_end;
        // Chunks are padded to an even length; some writers omit the last pad.
        let end = (payload_end + payload.len() % 2).min(body_end);

        let kind = match name {
            b"VP8X" | b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" => PartKind::Image,
            b"ICCP" => PartKind::Icc,
            b"EXIF" => PartKind::Exif,
            b"XMP " => PartKind::Xmp,
            b"C2PA" => jumbf_kind(&b[payload.clone()]),
            _ => PartKind::Unknown,
        };
        parts.push(Part {
            kind,
            label: chunk_label(name),
            range: pos..end,
            payload,
        });
        pos = end;
    }
    push_trailing(&mut parts, body_end, b.len());
    Ok(parts)
}
