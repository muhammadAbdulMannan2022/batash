//! Hides harmless stand-ins in pictures and looks for them.

use std::io::{Cursor, Write};

use batash_transforms::{Hidden, HiddenKind, PartKind, find_hidden, identify, records, scan};
use flate2::{Compression, write::ZlibEncoder};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

fn encoded(format: ImageFormat) -> Vec<u8> {
    let img = RgbImage::from_fn(64, 48, |x, y| Rgb([(x * 3) as u8, (y * 5) as u8, 9]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::from(img).write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// A PNG with one more chunk. The scanner does not read checksums.
fn png_with(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let png = encoded(ImageFormat::Png);
    let length = u32::try_from(data.len()).unwrap().to_be_bytes();
    [&png[..33], &length, name, data, &[0; 4], &png[33..]].concat()
}

fn jpeg_with(marker: u8, data: &[u8]) -> Vec<u8> {
    let jpeg = encoded(ImageFormat::Jpeg);
    let length = u16::try_from(data.len() + 2).unwrap().to_be_bytes();
    [&jpeg[..2], &[0xff, marker], &length, data, &jpeg[2..]].concat()
}

fn packed(data: &[u8]) -> Vec<u8> {
    let mut out = ZlibEncoder::new(Vec::new(), Compression::best());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}

fn find(bytes: &[u8]) -> Vec<Hidden> {
    let (format, parts) = scan(bytes).unwrap();
    find_hidden(bytes, format, &parts)
}

fn windows_program() -> Vec<u8> {
    let mut out = b"MZ".to_vec();
    out.resize(0x3c, 0);
    out.extend(0x40_u32.to_le_bytes());
    out.extend(b"PE\0\0");
    out
}

#[test]
fn files_after_the_picture_are_named() {
    let files: [(&[u8], &str); 7] = [
        (b"PK\x03\x04rest", "a ZIP archive"),
        (b"%PDF-1.7", "a PDF document"),
        (&windows_program(), "a Windows program"),
        (b"\x7fELF\x02\x01\x01", "a Linux program"),
        (b"\0\0\0\x18ftypisom", "an MP4 video"),
        (b"#!/bin/sh", "a shell script"),
        (&encoded(ImageFormat::Png), "a PNG picture"),
    ];
    for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
        let picture = encoded(format);
        assert_eq!(find(&picture), [], "{format:?}");
        for (file, name) in &files {
            assert_eq!(identify(file), Some(*name));
            let found = find(&[&picture, *file].concat());
            assert_eq!(found[0].what, *name, "{format:?}");
            assert_eq!(found[0].offset, picture.len());
        }
        // A little padding does not hide a file.
        let found = find(&[&picture, b"....PK\x03\x04".as_slice()].concat());
        assert_eq!(
            (found[0].what.as_str(), found[0].offset),
            ("a ZIP archive", picture.len() + 4)
        );
    }
}

#[test]
fn files_and_scripts_inside_metadata_are_found() {
    let wide: Vec<u8> = "<Script>".bytes().flat_map(|b| [b, 0]).collect();
    let compressed = [b"Comment\0\0".as_slice(), &packed(b"hi <?PHP system()")].concat();
    let after_the_end = [b"Comment\0\0".as_slice(), &packed(b"hi"), b"<?php"].concat();
    let international = [b"Comment\0\x01\0en\0\0".as_slice(), &packed(b"<script>")].concat();
    for (file, kind, what) in [
        (
            png_with(b"tEXt", b"Comment\0<?php x"),
            HiddenKind::Script,
            "<?php",
        ),
        (png_with(b"zTXt", &compressed), HiddenKind::Script, "<?php"),
        (
            png_with(b"zTXt", &after_the_end),
            HiddenKind::Script,
            "<?php",
        ),
        (
            png_with(b"iTXt", &international),
            HiddenKind::Script,
            "<script",
        ),
        (
            png_with(b"abCd", &windows_program()),
            HiddenKind::File,
            "Windows",
        ),
        (png_with(b"eXIf", &wide), HiddenKind::Script, "<script"),
        (
            jpeg_with(0xfe, b"run PowerShell -enc"),
            HiddenKind::Script,
            "powershell",
        ),
        (
            jpeg_with(0xe1, b"Exif\0\0..PK\x03\x04"),
            HiddenKind::File,
            "ZIP",
        ),
        // Parts needed for the picture can hold things too.
        (
            jpeg_with(0xe2, b"ICC_PROFILE\0\x01\x01<?php"),
            HiddenKind::Script,
            "<?php",
        ),
        (png_with(b"IDAT", b"....<?php"), HiddenKind::Script, "<?php"),
    ] {
        let found = find(&file);
        assert_eq!(found[0].kind, kind, "{what}: {found:?}");
        assert!(found[0].what.contains(what), "{found:?}");
    }
}

#[test]
fn odd_structure_is_reported() {
    let only = |bytes: &[u8]| {
        let found = find(bytes);
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].to_string()
    };
    assert!(only(&png_with(b"abCd", b"?")).contains("\"abCd\""));
    assert!(only(&png_with(b"tEXt", &vec![b'a'; 2 << 20])).contains("unusually large"));
    let png = encoded(ImageFormat::Png);
    let twice = [&png[..], &png[png.len() - 12..]].concat();
    assert!(only(&twice).contains("second end marker"));
    let jpeg = encoded(ImageFormat::Jpeg);
    assert!(only(&[&jpeg[..], b"x\xff\xd9"].concat()).contains("second end marker"));
    assert!(only(&[&jpeg[..], b"x"].concat()).contains("unknown type"));
}

#[test]
fn compressed_bombs_and_damage_are_unreadable_not_ignored() {
    let bomb = [b"a\0\0".as_slice(), &packed(&vec![0; 40 << 20])].concat();
    let cut = [b"a\0\0".as_slice(), &packed(b"<script>")[..6]].concat();
    for data in [bomb.as_slice(), &cut, b"a\0\0rubbish", b"no end", b""] {
        assert_eq!(
            find(&png_with(b"zTXt", data))[0].kind,
            HiddenKind::Unreadable
        );
    }
}

#[test]
fn ordinary_things_are_not_reported() {
    let jpeg = encoded(ImageFormat::Jpeg);
    let thumbnail = [b"Exif\0\0".as_slice(), &jpeg].concat();
    for file in [
        jpeg_with(0xe1, &thumbnail),
        jpeg_with(0xfe, b"MZ, PK and PHP are only letters here"),
        png_with(b"tEXt", b"Comment\0a photo of my script"),
        png_with(b"iTXt", b"Title\0\0\0\0\0plain"),
        png_with(b"zTXt", &[b"a\0\0".as_slice(), &packed(b"plain")].concat()),
        // Short signatures appear in compressed pixels by chance.
        png_with(b"IDAT", b"PK\x03\x04"),
    ] {
        assert_eq!(find(&file), []);
    }
}

#[test]
fn chunk_names_cannot_control_a_terminal() {
    let label = &scan(&png_with(b"a\x1b[J", b"")).unwrap().1[2].label;
    assert!(!label.contains('\x1b'), "{label:?}");
}

#[test]
fn split_records_are_searched_once_and_as_a_whole() {
    let jpeg = encoded(ImageFormat::Jpeg);
    let segment = |number: u8, text: &[u8]| {
        let head = [b"JP\0\x01\0\0\0".as_slice(), &[number], b"\0\0\0\x26jumb"].concat();
        let length = u16::try_from(head.len() + text.len() + 2).unwrap();
        [&[0xff, 0xeb], &length.to_be_bytes()[..], &head, text].concat()
    };
    let first = segment(1, b"\0\0\0\x1ejumdc2pa <scr");
    let file = [&jpeg[..2], &first, &segment(2, b"ipt>"), &jpeg[2..]].concat();
    let (format, parts) = scan(&file).unwrap();
    let split = records(&file, format, &parts)
        .into_iter()
        .filter(|r| r.kind == PartKind::C2pa)
        .map(|r| r.parts.len())
        .collect::<Vec<_>>();
    assert_eq!(split, [2]);
    assert!(find(&file)[0].what.contains("<script"));
}
