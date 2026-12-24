//! Finds other files, scripts and odd structure inside a picture file.
//!
//! This recognises common things by their first bytes or typical words. Finding
//! nothing does not mean that a file is safe.

use std::{borrow::Cow, fmt, io::Read};

use flate2::read::ZlibDecoder;
use serde::Serialize;

use crate::{Format, Part, PartKind, origin::joined};

/// Compressed text may unpack to this much per picture. A few kilobytes can
/// otherwise turn into gigabytes.
const MAX_UNPACKED: usize = 32 << 20;
/// Metadata above this is unusual, though not wrong.
const LARGE_METADATA: usize = 1 << 20;

/// The contents of one part, or of several that belong together.
pub struct Record<'a> {
    pub kind: PartKind,
    pub label: &'a str,
    /// Positions of its parts in the list given to [`records`].
    pub parts: Vec<usize>,
    /// Where it starts in the file.
    pub offset: usize,
    /// Unpacked contents, or `None` if they are damaged or too large to unpack.
    pub data: Option<Cow<'a, [u8]>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HiddenKind {
    /// Another file.
    File,
    /// Text that a browser, server or shell could run.
    Script,
    /// Compressed contents that could not be read, and so not checked.
    Unreadable,
    /// Unusual, but not a sign of danger by itself.
    Odd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hidden {
    pub kind: HiddenKind,
    pub what: String,
    /// The part of the picture file that holds it.
    pub place: String,
    pub offset: usize,
}

impl fmt::Display for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in {}", self.what, self.place)
    }
}

/// Groups all parts of a file into records that can be searched.
pub fn records<'a>(bytes: &'a [u8], format: Format, parts: &'a [Part]) -> Vec<Record<'a>> {
    let mut out: Vec<Record> = Vec::new();
    let mut split = [
        (PartKind::Xmp, None),
        (PartKind::C2pa, None),
        (PartKind::Jumbf, None),
    ];
    let mut budget = MAX_UNPACKED;
    for (index, part) in parts.iter().enumerate() {
        let mut data = Some(Cow::Borrowed(&bytes[part.payload.clone()]));
        if format == Format::Jpeg {
            if let Some((kind, seen)) = split.iter_mut().find(|(kind, _)| *kind == part.kind) {
                if let Some(at) = *seen {
                    let record: &mut Record = &mut out[at];
                    record.parts.push(index);
                    continue;
                }
                *seen = Some(out.len());
                data = Some(Cow::Owned(joined(bytes, format, parts, *kind)));
            } else if part.label == "SOS" {
                // The compressed pixels follow the segment itself.
                data = Some(Cow::Borrowed(&bytes[part.range.clone()]));
            }
        } else if format == Format::Png {
            data = unpack(&part.label, &bytes[part.payload.clone()], &mut budget);
        }
        out.push(Record {
            kind: part.kind,
            label: &part.label,
            parts: vec![index],
            offset: part.payload.start,
            data,
        });
    }
    out
}

/// Unpacks a compressed PNG text or colour profile. Its name is kept in front.
fn unpack<'a>(label: &str, data: &'a [u8], budget: &mut usize) -> Option<Cow<'a, [u8]>> {
    let end_of_text = |from: usize| {
        let length = data.get(from..)?.iter().position(|b| *b == 0)?;
        Some(from + length + 1)
    };
    let start = match label {
        "zTXt" | "iCCP" => end_of_text(0)? + 1,
        "iTXt" => {
            let flag = end_of_text(0)?;
            if data.get(flag) != Some(&1) {
                return Some(Cow::Borrowed(data));
            }
            // Compression method, language and translated name come first.
            end_of_text(end_of_text(flag + 2)?)?
        }
        _ => return Some(Cow::Borrowed(data)),
    };
    let packed = data.get(start..)?;
    let mut out = data[..start].to_vec();
    let mut reader = ZlibDecoder::new(packed).take(*budget as u64 + 1);
    let result = reader.read_to_end(&mut out);
    let unpacked = out.len() - start;
    let fits = unpacked <= *budget;
    *budget = budget.saturating_sub(unpacked);
    result.ok().filter(|_| fits)?;
    // Anything after the compressed data is ignored by viewers, but not by us.
    let used = usize::try_from(reader.into_inner().total_in()).ok()?;
    out.extend_from_slice(packed.get(used..).unwrap_or_default());
    Some(Cow::Owned(out))
}

impl Record<'_> {
    /// Whether the contents include `text`, in any letter case, as plain text or
    /// as UTF-16, which Windows uses in EXIF comments.
    pub fn mentions(&self, text: &str) -> bool {
        self.data
            .as_deref()
            .is_some_and(|data| (0..data.len()).any(|at| text_at(&data[at..], text.as_bytes())))
    }

    /// Files and scripts in this record, each named once.
    pub fn hidden(&self) -> Vec<Hidden> {
        let place = self.place();
        let Some(data) = self.data.as_deref() else {
            return vec![Hidden {
                kind: HiddenKind::Unreadable,
                what: "compressed data that cannot be read".into(),
                place,
                offset: self.offset,
            }];
        };
        let mut found: Vec<Hidden> = Vec::new();
        let mut add = |kind, what: String, at: usize| {
            if !found.iter().any(|h| h.what == what) {
                // Positions inside unpacked data mean nothing in the file.
                let at = if matches!(self.data, Some(Cow::Borrowed(_))) {
                    at
                } else {
                    0
                };
                found.push(Hidden {
                    kind,
                    what,
                    place: place.clone(),
                    offset: self.offset + at,
                });
            }
        };

        let trailing = self.kind == PartKind::Trailing;
        let pixels = self.holds_pixels();
        if !pixels && let Some(what) = identify(data) {
            // Thumbnails are normal inside metadata.
            if trailing || !what.ends_with("picture") {
                add(HiddenKind::File, what.into(), 0);
            }
        }
        // Compressed pixels are close to random, so only long texts are looked
        // for there. Short signatures would appear by chance.
        let scripts = if pixels { &SCRIPTS[..2] } else { &SCRIPTS[..] };
        for at in 0..data.len() {
            let rest = &data[at..];
            if !pixels && let Some(what) = file_at(rest) {
                add(HiddenKind::File, what.into(), at);
            }
            if let Some(text) = scripts.iter().find(|s| text_at(rest, s.as_bytes())) {
                add(HiddenKind::Script, format!("script text \"{text}\""), at);
            }
        }
        if trailing {
            let second_end =
                data.windows(8).any(|w| w == b"IEND\xaeB`\x82") || data.ends_with(&[0xff, 0xd9]);
            if found.is_empty() {
                let what = if second_end {
                    "data with a second end marker"
                } else {
                    "data of an unknown type"
                };
                found.push(Hidden {
                    kind: HiddenKind::Odd,
                    what: what.into(),
                    place,
                    offset: self.offset,
                });
            }
        }
        found
    }

    fn holds_pixels(&self) -> bool {
        self.kind == PartKind::Image
            && ["IDAT", "fdAT", "SOS", "VP8", "VP8L", "ALPH", "ANMF"].contains(&self.label)
    }

    fn place(&self) -> String {
        match self.kind {
            PartKind::Trailing => "the data after the picture".into(),
            PartKind::Image => format!("the picture data ({})", self.label),
            PartKind::Unknown => format!("the unknown part \"{}\"", self.label),
            kind => format!("the {kind}"),
        }
    }
}

/// Everything unusual in a picture file.
pub fn find_hidden(bytes: &[u8], format: Format, parts: &[Part]) -> Vec<Hidden> {
    let mut found: Vec<Hidden> = Vec::new();
    for record in records(bytes, format, parts) {
        found.extend(record.hidden());
        if record.kind == PartKind::Unknown {
            found.push(Hidden {
                kind: HiddenKind::Odd,
                what: "data that Batash does not know".into(),
                place: record.place(),
                offset: record.offset,
            });
        }
    }
    let metadata: usize = parts
        .iter()
        .filter(|p| p.kind.is_metadata() && p.kind != PartKind::Trailing)
        .map(|p| p.range.len())
        .sum();
    if metadata > LARGE_METADATA {
        found.push(Hidden {
            kind: HiddenKind::Odd,
            what: format!("{:.1} MB", metadata as f64 / (1 << 20) as f64),
            place: "the metadata, which is unusually large".into(),
            offset: 0,
        });
    }
    found
}

/// Names the type of a whole file from its first bytes.
pub fn identify(data: &[u8]) -> Option<&'static str> {
    const STARTS: [(&[u8], &str); 11] = [
        (b"\xff\xd8\xff", "a JPEG picture"),
        (b"\x89PNG\r\n\x1a\n", "a PNG picture"),
        (b"GIF8", "a GIF picture"),
        (b"\x1f\x8b\x08", "a gzip archive"),
        (b"BZh", "a bzip2 archive"),
        (b"\xcf\xfa\xed\xfe", "a macOS program"),
        (b"\xce\xfa\xed\xfe", "a macOS program"),
        (b"\xca\xfe\xba\xbe", "a macOS or Java program"),
        (b"\0asm", "a WebAssembly program"),
        (b"#!/", "a shell script"),
        (b"#! /", "a shell script"),
    ];
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Some("a WebP picture");
    }
    STARTS
        .iter()
        .find(|(start, _)| data.starts_with(start))
        .map(|(_, name)| *name)
        .or_else(|| file_at(data))
}

/// Recognises a file at the start of `data` by a signature that is long enough
/// not to appear by chance.
fn file_at(data: &[u8]) -> Option<&'static str> {
    // Called for every byte, so leave quickly.
    match data.first()? {
        b'P' if data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06") => {
            Some("a ZIP archive")
        }
        b'%' if data.starts_with(b"%PDF-") => Some("a PDF document"),
        b'R' if data.starts_with(b"Rar!\x1a\x07") => Some("a RAR archive"),
        b'7' if data.starts_with(b"7z\xbc\xaf\x27\x1c") => Some("a 7-Zip archive"),
        0xd0 if data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") => {
            Some("an old Office document or Windows installer")
        }
        0x7f if data.starts_with(b"\x7fELF") && matches!(data.get(4..6), Some([1 | 2, 1 | 2])) => {
            Some("a Linux program")
        }
        // "MZ" alone is too short: it must point to a second signature.
        b'M' if data.starts_with(b"MZ") => {
            let at = data.get(0x3c..0x40)?;
            let at = u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize;
            (data.get(at..)?.starts_with(b"PE\0\0")).then_some("a Windows program")
        }
        // MP4 and its relatives: the size of the first box, then "ftyp".
        0 if data.get(4..8) == Some(b"ftyp") && data[..3] == [0; 3] => match data.get(8..12) {
            Some(b"avif" | b"avis" | b"heic" | b"heix" | b"mif1") => Some("a HEIC or AVIF picture"),
            _ => Some("an MP4 video"),
        },
        _ => None,
    }
}

/// Text that has no reason to be in a picture. The first two are also searched
/// for in the compressed pixels, where attackers have hidden them before.
const SCRIPTS: [&str; 14] = [
    "<script",
    "<?php",
    "<iframe",
    "<html",
    "<!doctype html",
    "<%@",
    "#!/bin/",
    "#!/usr/bin/",
    "javascript:",
    "vbscript:",
    "powershell",
    "cmd.exe",
    "base64_decode(",
    "onerror=",
];

/// Whether `data` starts with `text` (lower case), as single bytes or UTF-16.
fn text_at(data: &[u8], text: &[u8]) -> bool {
    let same = |a: u8, b: u8| a.eq_ignore_ascii_case(&b);
    if !data.first().is_some_and(|b| same(*b, text[0])) {
        return false;
    }
    let plain = data.get(..text.len());
    plain.is_some_and(|d| d.eq_ignore_ascii_case(text))
        || data.get(..text.len() * 2 - 1).is_some_and(|d| {
            d.chunks(2)
                .zip(text)
                .all(|(pair, t)| same(pair[0], *t) && pair.get(1).is_none_or(|zero| *zero == 0))
        })
}
