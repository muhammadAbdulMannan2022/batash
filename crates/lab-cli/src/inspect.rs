use std::{fs, io::Cursor, path::Path};

use anyhow::{Context, Result};
use batash_metrics::{SpectralSummary, luma_over_white, sha256_hex, spectral_summary};
use batash_transforms::{ExifSummary, Format, PartKind, exif_summary, scan};
use image::{ImageDecoder, ImageReader};
use serde::Serialize;

#[derive(Serialize)]
struct Report {
    path: String,
    format: Format,
    width: u32,
    height: u32,
    /// Pixel layout after decoding, such as `Rgb8`.
    color_type: String,
    has_alpha: bool,
    byte_size: usize,
    sha256: String,
    has_metadata: bool,
    /// Metadata and the colour profile; plain image data is left out.
    embedded: Vec<Embedded>,
    exif: Option<ExifSummary>,
    spectrum: Option<SpectralSummary>,
}

#[derive(Serialize)]
struct Embedded {
    kind: PartKind,
    label: String,
    offset: usize,
    bytes: usize,
}

pub fn run(path: &Path, json: bool) -> Result<()> {
    let report = inspect(path).with_context(|| format!("cannot inspect {}", path.display()))?;
    if json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        print_text(&report);
    }
    Ok(())
}

fn inspect(path: &Path) -> Result<Report> {
    let bytes = fs::read(path)?;
    let (format, parts) = scan(&bytes)?;

    let decoder = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()?
        .into_decoder()?;
    let color = decoder.color_type();
    let image = image::DynamicImage::from_decoder(decoder)?;
    let (width, height) = (image.width(), image.height());

    Ok(Report {
        path: path.display().to_string(),
        format,
        width,
        height,
        color_type: format!("{color:?}"),
        has_alpha: color.has_alpha(),
        byte_size: bytes.len(),
        sha256: sha256_hex(&bytes),
        has_metadata: parts.iter().any(|p| p.kind.is_metadata()),
        exif: parts
            .iter()
            .filter(|p| p.kind == PartKind::Exif)
            .find_map(|p| exif_summary(&bytes[p.payload.clone()])),
        embedded: parts
            .into_iter()
            .filter(|p| p.kind != PartKind::Image)
            .map(|p| Embedded {
                kind: p.kind,
                label: p.label,
                offset: p.range.start,
                bytes: p.range.len(),
            })
            .collect(),
        spectrum: spectral_summary(&luma_over_white(&image), width as usize, height as usize),
    })
}

fn print_text(r: &Report) {
    println!("{}", r.path);
    println!(
        "  image     {:?} {}x{} {}{}",
        r.format,
        r.width,
        r.height,
        r.color_type,
        if r.has_alpha { " (alpha)" } else { "" }
    );
    println!("  size      {} bytes", r.byte_size);
    println!("  sha256    {}", r.sha256);
    println!(
        "  metadata  {}",
        if r.has_metadata { "present" } else { "none" }
    );
    for e in &r.embedded {
        println!(
            "    {:<20} {:<9} {:>8} bytes at {}",
            e.kind.to_string(),
            e.label,
            e.bytes,
            e.offset
        );
    }
    if let Some(e) = &r.exif {
        println!(
            "  exif      {} fields, GPS: {}, thumbnail: {}, orientation: {}",
            e.field_count,
            yes_no(e.has_gps),
            yes_no(e.has_thumbnail),
            e.orientation.map_or("unset".into(), |o| o.to_string())
        );
        for (name, value) in [("software", &e.software), ("camera", &e.camera)] {
            if let Some(value) = value {
                println!("    {name}: {value}");
            }
        }
    }
    match r.spectrum {
        Some(s) => println!(
            "  spectrum  low {:.4}%  mid {:.4}%  high {:.4}%",
            s.low * 100.0,
            s.mid * 100.0,
            s.high * 100.0
        ),
        None => println!("  spectrum  none (flat image)"),
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}
