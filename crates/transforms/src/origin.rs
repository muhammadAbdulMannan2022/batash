//! Reads what a file says about its own origin.
//!
//! These are claims, not proof. Signatures are not checked, and a file without
//! any claim can still come from an AI generator.

use serde::Serialize;

use crate::{Format, Part, PartKind, records};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct OriginClaims {
    /// The file labels itself as made, or partly made, by generative AI.
    pub ai_generated: bool,
    /// The file says that an invisible watermark was added to the pixels.
    pub pixel_watermark: bool,
    /// Descriptions of the recorded editing steps, in file order.
    pub history: Vec<String>,
    /// Names of text blocks in which image generators store their settings.
    pub generator_settings: Vec<String>,
}

/// IPTC terms for AI-made and partly AI-made pictures.
const AI_SOURCES: [&[u8]; 2] = [
    b"digitalsourcetype/trainedAlgorithmicMedia",
    b"digitalsourcetype/compositeWithTrainedAlgorithmicMedia",
];
const GENERATOR_KEYS: [&str; 5] = [
    "parameters",
    "prompt",
    "workflow",
    "invokeai_metadata",
    "Dream",
];

pub fn origin_claims(bytes: &[u8], format: Format, parts: &[Part]) -> OriginClaims {
    let mut claims = OriginClaims::default();
    let manifest = joined(bytes, format, parts, PartKind::C2pa);
    for part in parts {
        let data = &bytes[part.payload.clone()];
        match part.kind {
            PartKind::Text if format == Format::Png => {
                let key = data.split(|b| *b == 0).next().unwrap_or_default();
                if let Some(key) = GENERATOR_KEYS.iter().find(|k| k.as_bytes() == key) {
                    claims.generator_settings.push((*key).to_owned());
                }
            }
            _ => {}
        }
    }
    claims.ai_generated = names_ai_source(&manifest)
        || names_ai_source_in_xmp(bytes, format, parts)
        || !claims.generator_settings.is_empty();
    claims.history = descriptions(&manifest);
    claims.pixel_watermark = contains(&manifest, b"c2pa.watermarked")
        || claims
            .history
            .iter()
            .any(|h| h.to_lowercase().contains("watermark"));
    claims
}

/// All contents of one kind, put back together.
///
/// A JPEG segment holds at most 64 KB, so larger XMP and JUMBF records are split
/// over several, each with its own header. Text can be cut in two at the seam,
/// and looking at the segments one by one would miss it.
pub(crate) fn joined(bytes: &[u8], format: Format, parts: &[Part], kind: PartKind) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts.iter().filter(|p| p.kind == kind) {
        let data = &bytes[part.payload.clone()];
        let skip = match kind {
            _ if format != Format::Jpeg => 0,
            // 8 bytes of numbering. All but the first segment then repeat the
            // 8-byte box header.
            PartKind::C2pa | PartKind::Jumbf if out.is_empty() => 8,
            PartKind::C2pa | PartKind::Jumbf => 16,
            // Name (35), identifier (32), full length (4) and offset (4).
            PartKind::Xmp if data.starts_with(b"http://ns.adobe.com/xmp/extension/\0") => 75,
            _ => 0,
        };
        out.extend_from_slice(data.get(skip..).unwrap_or_default());
    }
    out
}

fn contains(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|w| w == needle)
}

fn names_ai_source(data: &[u8]) -> bool {
    AI_SOURCES.iter().any(|source| contains(data, source))
}

/// XMP can be split in a JPEG and compressed in a PNG; records undo both.
fn names_ai_source_in_xmp(bytes: &[u8], format: Format, parts: &[Part]) -> bool {
    let xmp: Vec<Part> = parts
        .iter()
        .filter(|p| p.kind == PartKind::Xmp)
        .cloned()
        .collect();
    records(bytes, format, &xmp)
        .iter()
        .any(|r| r.data.as_deref().is_some_and(names_ai_source))
}

/// Finds CBOR `"description": "..."` pairs without decoding the whole manifest.
fn descriptions(manifest: &[u8]) -> Vec<String> {
    /// Real files have a handful. A crafted one could hold a million.
    const MOST: usize = 50;
    const KEY: &[u8] = b"\x6bdescription"; // 0x6b: a text string of 11 bytes
    let mut found: Vec<String> = Vec::new();
    for at in 0..manifest.len() {
        if found.len() == MOST {
            break;
        }
        let Some(rest) = manifest[at..].strip_prefix(KEY) else {
            continue;
        };
        let text = match rest {
            [head @ 0x60..=0x77, text @ ..] => text.get(..usize::from(head - 0x60)),
            [0x78, len, text @ ..] => text.get(..usize::from(*len)),
            [0x79, high, low, text @ ..] => {
                text.get(..usize::from(u16::from_be_bytes([*high, *low])))
            }
            _ => None,
        };
        let Some(Ok(text)) = text.map(str::from_utf8) else {
            continue;
        };
        // The text comes from a stranger's file and may be shown in a terminal,
        // where control characters could hide or fake output.
        let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
        let text = text.trim().to_owned();
        if !text.is_empty() && !found.contains(&text) {
            found.push(text);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(kind: PartKind, len: usize) -> Part {
        Part {
            kind,
            label: String::new(),
            range: 0..len,
            payload: 0..len,
        }
    }

    #[test]
    fn reads_claims_from_a_manifest() {
        let mut data = b"\x6bdescription\x78\x1eAdded an invisible\x1b[2J watermark".to_vec();
        data[13] = u8::try_from(data.len() - 14).unwrap();
        data.extend(b"\x6bdescription\x67Created");
        data.extend(b"http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia");
        let claims = origin_claims(&data, Format::Webp, &[part(PartKind::C2pa, data.len())]);
        assert!(claims.ai_generated && claims.pixel_watermark);
        // The escape character is gone, so a terminal shows harmless text.
        assert_eq!(
            claims.history,
            ["Added an invisible[2J watermark", "Created"]
        );
    }

    #[test]
    fn a_claim_split_over_jpeg_segments_is_found() {
        let source = AI_SOURCES[0];
        let mut data = b"JP\0\x01\0\0\0\x01".to_vec();
        data.extend(&source[..20]);
        let first = data.len();
        data.extend(b"JP\0\x01\0\0\0\x02\0\0\0\0jumb");
        data.extend(&source[20..]);
        let mut parts = [part(PartKind::C2pa, first), part(PartKind::C2pa, 0)];
        parts[1].payload = first..data.len();
        assert!(origin_claims(&data, Format::Jpeg, &parts).ai_generated);
    }

    #[test]
    fn ordinary_and_damaged_data_claim_nothing() {
        for data in [
            b"digitalsourcetype/digitalCapture".as_slice(),
            b"\x6bdescription\x79\xff\xffshort",
            b"\x6bdescription",
            b"",
        ] {
            let claims = origin_claims(data, Format::Webp, &[part(PartKind::C2pa, data.len())]);
            assert_eq!(claims, OriginClaims::default());
        }
    }

    #[test]
    fn generator_settings_in_png_text_are_recognised() {
        let data = b"parameters\0a cat";
        let parts = [part(PartKind::Text, data.len())];
        let claims = origin_claims(data, Format::Png, &parts);
        assert_eq!(claims.generator_settings, ["parameters"]);
        assert!(claims.ai_generated);
    }
}
