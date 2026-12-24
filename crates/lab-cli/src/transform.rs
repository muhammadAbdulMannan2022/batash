use std::{io::Cursor, path::Path};

use anyhow::Result;
use batash_transforms::{QualityReference, Transform};
use image::ImageFormat;

use crate::{compare::print_quality, files, gate::Gate};

pub fn run(
    path: &Path,
    transform: Transform,
    seed: Option<u64>,
    out_dir: &Path,
    gate: &Gate,
) -> Result<()> {
    let source = gate.read(path)?;
    let original = batash_transforms::decode(&source)?;
    gate.check_result(path, &original, &[transform])?;
    let changed = transform.apply(&original, seed)?;

    let extension = match transform {
        Transform::Jpeg(_) => "jpg",
        Transform::Webp(_) => "webp",
        _ => "png",
    };
    let bytes = match changed.encoded {
        Some(bytes) => bytes,
        None => {
            let mut png = Cursor::new(Vec::new());
            changed.image.write_to(&mut png, ImageFormat::Png)?;
            png.into_inner()
        }
    };
    let mut tag = transform.to_string().replace(':', "-");
    if let Some(seed) = seed.filter(|_| transform.is_random()) {
        tag += &format!("-seed-{seed}");
    }
    let out = files::write_artifact(path, out_dir, &tag, Some(extension.as_ref()), &bytes)?;

    println!("{} -> {}", path.display(), out.display());
    println!("size             {} -> {} bytes", source.len(), bytes.len());
    let (a, b) = transform.align(&original, &changed.image);
    print_quality(&batash_metrics::compare(&a, &b)?);
    match transform.quality_reference() {
        QualityReference::Direct => {}
        QualityReference::SameCrop => {
            println!("note             compared with the same region of the original");
        }
        QualityReference::ScaledBack => {
            println!("note             compared after scaling back to the original size");
        }
    }
    Ok(())
}
