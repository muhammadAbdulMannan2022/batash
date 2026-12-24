use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use batash_transforms::Format;

/// Writes `<out_dir>/<name of source>.<tag>.<extension>` without overwriting.
pub fn write_artifact(
    source: &Path,
    out_dir: &Path,
    tag: &str,
    extension: Option<&std::ffi::OsStr>,
    bytes: &[u8],
) -> Result<PathBuf> {
    let mut name = source.file_stem().context("not a file name")?.to_owned();
    name.push(".");
    name.push(tag);
    if let Some(extension) = extension {
        name.push(".");
        name.push(extension);
    }
    let out = out_dir.join(name);
    fs::create_dir_all(out_dir)?;
    batash_transforms::write_new(&out, bytes)
        .with_context(|| format!("cannot write {}", out.display()))?;
    Ok(out)
}

/// Replaces each directory with the images directly inside it, sorted by name.
pub fn expand(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut images = Vec::new();
    for path in paths {
        if !path.is_dir() {
            images.push(path.clone());
            continue;
        }
        let mut found = Vec::new();
        for entry in
            fs::read_dir(path).with_context(|| format!("cannot read {}", path.display()))?
        {
            let entry = entry?.path();
            let extension = entry.extension().unwrap_or_default().to_ascii_lowercase();
            if ["jpg", "jpeg", "png", "webp"]
                .iter()
                .any(|e| extension == *e)
            {
                found.push(entry);
            }
        }
        found.sort();
        images.extend(found);
    }
    Ok(images)
}

pub enum Name {
    /// It fits the contents, or there is no extension to judge.
    Fine,
    /// The extension of another picture format.
    OtherPicture,
    /// The extension of something that is not a picture.
    NotAPicture,
}

/// Compares the extension of a picture file with its real format.
pub fn check_name(path: &Path, format: Format) -> Name {
    let Some(extension) = path.extension() else {
        return Name::Fine;
    };
    let named = match extension.to_ascii_lowercase().to_str() {
        Some("jpg" | "jpeg" | "jpe" | "jfif") => Format::Jpeg,
        Some("png" | "apng") => Format::Png,
        Some("webp") => Format::Webp,
        _ => return Name::NotAPicture,
    };
    if named == format {
        Name::Fine
    } else {
        Name::OtherPicture
    }
}
