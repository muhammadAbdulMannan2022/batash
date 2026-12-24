//! The one place where pictures from outside are read.
//!
//! Everything is checked before the costly step it protects: the file size
//! before reading, the number of parts while scanning, and the dimensions before
//! decoding. A picture over a limit is reported and stopped, and the user
//! may decide to continue anyway.

use std::{
    cell::Cell,
    fmt,
    fs::{self, File},
    io::{self, Cursor, IsTerminal, Read, Write},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use batash_transforms::{Part, ScanError, Transform, scan, scan_up_to};
use clap::Args;
use image::{DynamicImage, ImageReader};

const MB: f64 = 1024.0 * 1024.0;
/// Enough for phones that attach a short video clip to each photo.
const MAX_METADATA: usize = 20 * 1024 * 1024;
const MAX_PARTS: usize = 10_000;

#[derive(Args, Clone, Copy, Default)]
pub struct Limits {
    /// Largest file to accept, in megabytes [default: 50]
    #[arg(long, global = true, value_parser = positive)]
    max_mb: Option<f64>,
    /// Largest picture to accept, in megapixels [default: 100]
    #[arg(long, global = true, value_parser = positive)]
    max_mp: Option<f64>,
    /// Continue with pictures over the size limits; never overwrites files
    #[arg(long, global = true)]
    force: bool,
}

impl Limits {
    pub fn are_given(&self) -> bool {
        self.max_mb.is_some() || self.max_mp.is_some() || self.force
    }
}

/// The picture is over a limit and nobody allowed it.
#[derive(Debug)]
pub struct Stopped {
    pub problems: Vec<String>,
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = self.problems.join("\n  - ");
        write!(
            f,
            "stopped by the size limits\n  - {list}\n  To continue anyway, add -force"
        )
    }
}

impl std::error::Error for Stopped {}

fn positive(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(v) if v > 0.0 && v.is_finite() => Ok(v),
        _ => Err("must be a number above 0".into()),
    }
}

pub struct Gate {
    max_mb: f64,
    max_mp: f64,
    /// Set by `-force`, or by answering "all".
    force: Cell<bool>,
    /// A person is there to answer. Scripts must never wait for one.
    can_ask: bool,
}

impl Gate {
    pub fn new(limits: Limits) -> Self {
        Self {
            max_mb: limits.max_mb.unwrap_or(50.0),
            max_mp: limits.max_mp.unwrap_or(100.0),
            force: Cell::new(limits.force),
            can_ask: io::stdin().is_terminal() && io::stderr().is_terminal(),
        }
    }

    /// A gate that never asks and cannot be forced, for use on servers.
    pub fn unattended(max_mb: f64, max_mp: f64) -> Self {
        Self {
            max_mb,
            max_mp,
            force: Cell::new(false),
            can_ask: false,
        }
    }

    /// Reads a picture file that is within the limits, or that the user allows.
    pub fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.read_checked(path)
            .with_context(|| format!("cannot open {}", path.display()))
    }

    /// Reads and decodes a picture.
    pub fn open(&self, path: &Path) -> Result<DynamicImage> {
        batash_transforms::decode(&self.read(path)?)
            .with_context(|| format!("cannot open {}", path.display()))
    }

    fn read_checked(&self, path: &Path) -> Result<Vec<u8>> {
        let info = fs::metadata(path)?;
        ensure!(info.is_file(), "it is not a regular file");
        let mut limit = (self.max_mb * MB) as u64;
        if info.len() > limit {
            self.allow(
                path,
                &[format!(
                    "the file is {:.1} MB (limit {} MB)",
                    info.len() as f64 / MB,
                    self.max_mb
                )],
            )?;
            limit = info.len();
        }
        let mut bytes = Vec::new();
        File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= limit,
            "the file grew while it was read"
        );

        let parts = match scan_up_to(&bytes, MAX_PARTS) {
            Err(ScanError::TooManyParts(_)) => {
                self.allow(
                    path,
                    &[format!(
                        "the file has more than {MAX_PARTS} separate parts, which is not normal"
                    )],
                )?;
                scan(&bytes)?.1
            }
            other => other?.1,
        };
        let problems = self.problems(&bytes, &parts)?;
        if !problems.is_empty() {
            self.allow(path, &problems)?;
        }
        Ok(bytes)
    }

    fn problems(&self, bytes: &[u8], parts: &[Part]) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let metadata: usize = parts
            .iter()
            .filter(|p| p.kind.is_metadata())
            .map(|p| p.range.len())
            .sum();
        if metadata > MAX_METADATA {
            problems.push(format!(
                "it carries {:.1} MB besides the picture itself (limit {} MB)",
                metadata as f64 / MB,
                MAX_METADATA as f64 / MB
            ));
        }
        // Reads the header only.
        let (width, height) = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()?
            .into_dimensions()?;
        problems.extend(self.too_large("it", width, height));
        Ok(problems)
    }

    fn too_large(&self, what: &str, width: u32, height: u32) -> Option<String> {
        let megapixels = f64::from(width) * f64::from(height) / 1e6;
        (megapixels > self.max_mp).then(|| {
            let megabytes = megapixels * 3e6 / MB;
            let memory = if megabytes < 1024.0 {
                format!("{megabytes:.0} MB")
            } else {
                format!("{:.1} GB", megabytes / 1024.0)
            };
            format!(
                "{what} claims {width} x {height}, or {megapixels:.1} megapixels (limit {}); \
                 the pixels alone would take about {memory} of memory",
                self.max_mp
            )
        })
    }

    /// Checks that a change such as `resize:4` does not itself create a picture
    /// over the limits.
    pub fn check_result(
        &self,
        path: &Path,
        image: &DynamicImage,
        steps: &[Transform],
    ) -> Result<()> {
        let mut size = (image.width(), image.height());
        for step in steps {
            let next = step.output_size(size.0, size.1);
            let grows =
                u64::from(next.0) * u64::from(next.1) > u64::from(size.0) * u64::from(size.1);
            size = next;
            if grows && let Some(problem) = self.too_large(&step.to_string(), size.0, size.1) {
                return self.allow(path, &[problem]);
            }
        }
        Ok(())
    }

    /// Shows why a picture was stopped, and returns `Ok` only if the user wants
    /// to continue.
    fn allow(&self, path: &Path, problems: &[String]) -> Result<()> {
        let list = problems.join("\n  - ");
        if self.force.get() {
            eprintln!("forced: {}\n  - {list}", path.display());
            return Ok(());
        }
        if !self.can_ask {
            return Err(Stopped {
                problems: problems.to_vec(),
            }
            .into());
        }
        eprint!(
            "\nSTOPPED: {}\n  - {list}\n\
             A picture like this can freeze or crash the computer.\n\
             Continue anyway? [y]es, [a]ll pictures, [N]o: ",
            path.display()
        );
        io::stderr().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        match answer.trim().to_lowercase().as_str() {
            "y" | "yes" => Ok(()),
            "a" | "all" => {
                self.force.set(true);
                Ok(())
            }
            _ => bail!("stopped by the size limits, as you chose"),
        }
    }
}
