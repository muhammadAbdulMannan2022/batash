use std::path::Path;

use anyhow::{Context, Result};
use batash_metrics::{Plane, SpectralSummary, sha256_hex, spectral_summary};
use batash_transforms::{
    ExifSummary, Format, Hidden, OriginClaims, PartKind, exif_summary, find_hidden, origin_claims,
    scan,
};
use image::DynamicImage;
use serde::Serialize;

use crate::{
    files::{Name, check_name},
    gate::Gate,
};

/// A crafted file can cause thousands of findings.
pub const MOST_SHOWN: usize = 20;

#[derive(Serialize)]
pub struct Report {
    pub path: String,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    /// Pixel layout after decoding, such as `Rgb8`.
    pub color_type: String,
    pub has_alpha: bool,
    pub byte_size: usize,
    pub sha256: String,
    pub has_metadata: bool,
    /// Metadata and the colour profile; plain image data is left out.
    pub embedded: Vec<Embedded>,
    /// The file name ends like another type of file.
    pub wrong_name: bool,
    /// Other files, scripts and odd structure. Empty does not mean safe.
    pub hidden: Vec<Hidden>,
    pub exif: Option<ExifSummary>,
    /// What the file claims about its origin; not verified.
    pub origin: OriginClaims,
    pub spectrum: Option<SpectralSummary>,
}

#[derive(Serialize)]
pub struct Embedded {
    pub kind: PartKind,
    pub label: String,
    pub offset: usize,
    pub bytes: usize,
}

pub fn run(path: &Path, json: bool, gate: &Gate) -> Result<()> {
    let bytes = gate.read(path)?;
    let report =
        inspect(path, &bytes).with_context(|| format!("cannot inspect {}", path.display()))?;
    if json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        print_text(&report);
    }
    Ok(())
}

pub fn origin(bytes: &[u8]) -> Result<OriginClaims> {
    let (format, parts) = scan(bytes)?;
    Ok(origin_claims(bytes, format, &parts))
}

pub fn inspect(path: &Path, bytes: &[u8]) -> Result<Report> {
    let (format, parts) = scan(bytes)?;

    let image: DynamicImage = batash_transforms::decode(bytes)?;
    let color = image.color();
    let (width, height) = (image.width(), image.height());

    Ok(Report {
        path: path.display().to_string(),
        format,
        width,
        height,
        color_type: format!("{color:?}"),
        has_alpha: color.has_alpha(),
        byte_size: bytes.len(),
        sha256: sha256_hex(bytes),
        has_metadata: parts.iter().any(|p| p.kind.is_metadata()),
        wrong_name: !matches!(check_name(path, format), Name::Fine),
        hidden: find_hidden(bytes, format, &parts),
        origin: origin_claims(bytes, format, &parts),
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
        spectrum: spectral_summary(&Plane::luma(&image)),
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
    if r.wrong_name {
        println!(
            "  name      does not fit: this is really a {} file",
            format!("{:?}", r.format).to_uppercase()
        );
    }
    for h in r.hidden.iter().take(MOST_SHOWN) {
        println!("  hidden    {h}, at {}", h.offset);
    }
    if r.hidden.len() > MOST_SHOWN {
        println!("  hidden    and {} more", r.hidden.len() - MOST_SHOWN);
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
    if r.origin.ai_generated {
        println!("  origin    labelled as AI-generated");
    }
    if r.origin.pixel_watermark {
        println!("  origin    says a pixel watermark was added");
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
