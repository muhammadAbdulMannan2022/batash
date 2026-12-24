//! Builds small files containing every kind of metadata and strips them.

use std::io::Cursor;

use batash_transforms::{Format, PartKind, exif_summary, scan, strip_bytes, write_new};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

fn encoded(format: ImageFormat) -> Vec<u8> {
    let img = RgbImage::from_fn(37, 23, |x, y| {
        Rgb([(x * 6) as u8, (y * 11) as u8, ((x * y) % 256) as u8])
    });
    let mut out = Cursor::new(Vec::new());
    DynamicImage::from(img).write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// Little-endian TIFF with an orientation of 6 and an empty GPS directory
/// holding one version field.
fn tiff() -> Vec<u8> {
    let mut t = b"II*\0\x08\0\0\0\x02\0".to_vec();
    t.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0"); // Orientation = 6
    t.extend(b"\x25\x88\x04\0\x01\0\0\0\x26\0\0\0"); // GPS directory at 38
    t.extend([0; 4]);
    t.extend(b"\x01\0\0\0\x01\0\x04\0\0\0\x02\x03\0\0\0\0\0\0"); // GPSVersionID
    t
}

fn c2pa() -> Vec<u8> {
    let mut b = b"\0\0\0\x26jumb\0\0\0\x1ejumdc2pa".to_vec();
    b.extend(b"\0\x11\0\x10\x80\0\0\xaa\0\x38\x9b\x71\x03c2pa\0");
    b
}

const XMP: &[u8] = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'></x:xmpmeta>";

fn segment(marker: u8, parts: &[&[u8]]) -> Vec<u8> {
    let data = parts.concat();
    let mut s = vec![0xff, marker];
    s.extend(u16::try_from(data.len() + 2).unwrap().to_be_bytes());
    s.extend(data);
    s
}

fn jpeg() -> Vec<u8> {
    let clean = encoded(ImageFormat::Jpeg);
    let (first, second) = (c2pa(), b"continued".to_vec());
    let mut out = clean[..2].to_vec();
    out.extend(segment(0xe1, &[b"Exif\0\0", &tiff()]));
    out.extend(segment(0xe1, &[b"http://ns.adobe.com/xap/1.0/\0", XMP]));
    out.extend(segment(0xeb, &[b"JP\0\x01\0\0\0\x01", &first]));
    out.extend(segment(0xeb, &[b"JP\0\x01\0\0\0\x02", &second]));
    out.extend(segment(0xed, &[b"Photoshop 3.0\0", b"8BIM"]));
    out.extend(segment(0xe2, &[b"ICC_PROFILE\0\x01\x01", b"profile"]));
    out.extend(segment(0xfe, &[b"a comment"]));
    let eoi = clean.len() - 2;
    out.extend(&clean[2..eoi]);
    // After the scan data, as a progressive file could have it.
    out.extend(segment(0xfe, &[b"late comment"]));
    out.extend(&clean[eoi..]);
    out.extend(b"appended secret");
    out
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |c, _| {
            (c >> 1) ^ (0xedb8_8320 * (c & 1))
        })
    })
}

fn png_chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let body = [name.as_slice(), data].concat();
    let mut c = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    c.extend(&body);
    c.extend(crc32(&body).to_be_bytes());
    c
}

fn png() -> Vec<u8> {
    let clean = encoded(ImageFormat::Png);
    let ihdr_end = 8 + 25;
    let mut out = clean[..ihdr_end].to_vec();
    out.extend(png_chunk(b"gAMA", &45455_u32.to_be_bytes()));
    out.extend(png_chunk(b"eXIf", &tiff()));
    out.extend(png_chunk(b"caBX", &c2pa()));
    let xmp = [b"XML:com.adobe.xmp\0\0\0\0\0".as_slice(), XMP].concat();
    out.extend(png_chunk(b"iTXt", &xmp));
    out.extend(png_chunk(b"tEXt", b"parameters\0a prompt"));
    out.extend(png_chunk(b"tIME", &[7, 234, 12, 23, 1, 2, 3]));
    out.extend(&clean[ihdr_end..]);
    out.extend(b"appended secret");
    out
}

fn riff_chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = name.to_vec();
    c.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    c.extend(data);
    if data.len() % 2 == 1 {
        c.push(0);
    }
    c
}

fn webp() -> Vec<u8> {
    let clean = encoded(ImageFormat::WebP);
    let mut body = b"WEBP".to_vec();
    body.extend(riff_chunk(
        b"VP8X",
        &[0x08 | 0x04, 0, 0, 0, 36, 0, 0, 22, 0, 0],
    ));
    body.extend(&clean[12..]);
    body.extend(riff_chunk(b"EXIF", &tiff()));
    body.extend(riff_chunk(b"XMP ", XMP));
    body.extend(riff_chunk(b"C2PA", &[c2pa(), vec![0]].concat())); // odd length
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend(body);
    out.extend(b"appended secret");
    out
}

fn metadata_kinds(bytes: &[u8]) -> Vec<PartKind> {
    let parts = scan(bytes).unwrap().1;
    parts
        .iter()
        .map(|p| p.kind)
        .filter(|k| k.is_metadata())
        .collect()
}

#[test]
fn every_kind_is_found_and_removed() {
    use PartKind::*;
    let cases = [
        (
            Format::Jpeg,
            jpeg(),
            vec![Exif, Xmp, C2pa, C2pa, Iptc, Text, Text, Trailing],
        ),
        (
            Format::Png,
            png(),
            vec![Exif, C2pa, Xmp, Text, Timestamp, Trailing],
        ),
        (Format::Webp, webp(), vec![Exif, Xmp, C2pa, Trailing]),
    ];
    for (format, source, expected) in cases {
        assert_eq!(scan(&source).unwrap().0, format);
        assert_eq!(metadata_kinds(&source), expected, "{format:?}");

        // strip_bytes itself checks that the decoded pixels are identical.
        let out = strip_bytes(&source).unwrap();
        assert_eq!(metadata_kinds(&out.bytes), [], "{format:?}");
        assert_eq!(out.removed.len(), expected.len());
        assert_eq!(out.lost_orientation, Some(6), "{format:?}");

        let again = strip_bytes(&out.bytes).unwrap();
        assert_eq!(again.bytes, out.bytes, "{format:?} strip is not stable");
        assert!(again.removed.is_empty());
    }
}

#[test]
fn display_related_parts_survive() {
    let has = |bytes: &[u8], label: &str| scan(bytes).unwrap().1.iter().any(|p| p.label == label);
    let jpeg = strip_bytes(&jpeg()).unwrap().bytes;
    assert!(has(&jpeg, "APP0") && has(&jpeg, "APP2"));
    assert!(has(&strip_bytes(&png()).unwrap().bytes, "gAMA"));
}

#[test]
fn webp_header_is_updated() {
    let out = strip_bytes(&webp()).unwrap().bytes;
    let size = u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize;
    assert_eq!(size + 8, out.len());
    assert_eq!(&out[12..16], b"VP8X");
    assert_eq!(out[20], 0);
}

#[test]
fn parts_cover_the_file_exactly() {
    for source in [jpeg(), png(), webp()] {
        let mut at = 0;
        for part in scan(&source).unwrap().1 {
            assert_eq!(part.range.start, at);
            at = part.range.end;
        }
        assert_eq!(at, source.len());
    }
}

#[test]
fn damaged_files_never_panic() {
    for source in [jpeg(), png(), webp()] {
        for len in 0..source.len() {
            let _ = scan(&source[..len]);
        }
        for i in 0..source.len() {
            let mut copy = source.clone();
            copy[i] = 0xff;
            let _ = scan(&copy);
        }
    }
    assert!(scan(b"GIF89a").is_err());
}

#[test]
fn exif_facts_are_read() {
    let s = exif_summary(&tiff()).unwrap();
    assert!(s.has_gps);
    assert!(!s.has_thumbnail);
    assert_eq!(s.orientation, Some(6));
}

#[test]
fn existing_files_are_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.png");
    write_new(&path, b"first").unwrap();
    assert!(write_new(&path, b"second").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn any_one_kind_can_be_removed_alone() {
    use batash_transforms::strip_where;
    for source in [jpeg(), png(), webp()] {
        for target in metadata_kinds(&source) {
            let out = strip_where(&source, |part| part.kind == target).unwrap();
            let mut expected = metadata_kinds(&source);
            expected.retain(|kind| *kind != target);
            assert_eq!(metadata_kinds(&out.bytes), expected);
        }
        // Asking to remove everything still leaves a working picture.
        let all = strip_where(&source, |_| true).unwrap().bytes;
        assert_eq!(all, strip_bytes(&source).unwrap().bytes);
    }
}
