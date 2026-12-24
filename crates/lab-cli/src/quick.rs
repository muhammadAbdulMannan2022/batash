//! The short form: `batash -d -rm -in photo.webp -out clean.webp`.

use std::{
    env,
    ffi::OsString,
    fs,
    io::{Cursor, IsTerminal},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use batash_metrics::{Plane, compare};
use batash_transforms::{
    Format, HiddenKind, PartKind, QualityReference, Transform, decode, scan, strip_bytes,
};
use batash_watermark::{DEFAULT_STRENGTH, DEFAULT_THRESHOLD, Detector};
use clap::Parser;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use crate::{
    files,
    gate::{Gate, Limits},
    inspect,
};

pub const HELP: &str = "\
Quick use:
  batash photo.webp                          what is hidden in this file?
  batash -rm photo.webp                      save a copy without metadata
  batash -d -rm -in a.webp -out b.webp       look, clean, and choose the name
  batash -rm -in photos/ -out clean/         clean a whole folder
  batash -in a.png -out b.webp -q 80         convert
  batash -mark 42 -t jpeg:60 -find 42 a.png  hide a mark, attack it, look for it

  -d            detect: metadata, location, AI labels, declared watermarks
  -rm           remove metadata; pixels stay identical
  -mark KEY     hide the open test watermark, using a number as the key
  -t CHANGE     change the picture; repeat to combine (see `batash transform -h`)
  -find KEY     look for the test watermark in the result
  -in, -i       files or folders; -in itself may be left out
  -out, -o      file or folder; the default is a new file beside the original
  -q N          quality for JPEG and WebP output, 1 to 100 [90]
  -seed N       seed for random changes [1]
  -json         print what -d finds as JSON
  -max-mb N     stop at files over N megabytes [50]
  -max-mp N     stop at pictures over N megapixels [100]
  -force        continue past those two limits without asking

Originals are never changed and existing files are never overwritten.";

#[derive(Parser)]
#[command(name = "batash", override_help = HELP)]
struct Quick {
    #[arg(short = 'd', long)]
    detect: bool,
    #[arg(long)]
    remove: bool,
    #[arg(long, value_name = "KEY")]
    mark: Option<u64>,
    #[arg(short = 't', long, value_name = "CHANGE")]
    transform: Vec<Transform>,
    #[arg(long, value_name = "KEY")]
    find: Option<u64>,
    #[arg(short = 'i', long = "in", num_args = 1.., value_name = "PATH")]
    input: Vec<PathBuf>,
    #[arg(short = 'o', long, value_name = "PATH")]
    out: Option<PathBuf>,
    #[arg(short = 'q', long, default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: u8,
    #[arg(long, default_value_t = 1)]
    seed: u64,
    #[arg(long, conflicts_with_all = ["remove", "mark", "transform", "find", "out"])]
    json: bool,
    #[command(flatten)]
    limits: Limits,
    paths: Vec<PathBuf>,
}

/// Whether the arguments use the short form rather than a named command.
pub fn matches(args: &[OsString], commands: &[&str]) -> bool {
    let Some(first) = args.get(1) else {
        return false;
    };
    match first.to_str() {
        Some("-h" | "--help" | "-V" | "--version" | "help") => false,
        Some(text) if text.starts_with('-') => true,
        Some(text) if commands.contains(&text) => false,
        _ => Path::new(first).exists(),
    }
}

/// Clap reads `-rm` as `-r -m`, so whole-word flags get their second dash here.
pub fn with_long_flags(args: Vec<OsString>) -> Vec<OsString> {
    args.into_iter()
        .map(|arg| match arg.to_str() {
            Some("-rm") => "--remove".into(),
            Some("-in") => "--in".into(),
            Some("-out") => "--out".into(),
            Some("-mark") => "--mark".into(),
            Some("-find") => "--find".into(),
            Some("-seed") => "--seed".into(),
            Some("-json") => "--json".into(),
            Some("-policy") => "--policy".into(),
            Some("-force") => "--force".into(),
            Some("-max-mb") => "--max-mb".into(),
            Some("-max-mp") => "--max-mp".into(),
            _ => arg,
        })
        .collect()
}

pub fn run(args: Vec<OsString>) -> Result<()> {
    let mut quick = Quick::parse_from(args);
    let mut given = std::mem::take(&mut quick.input);
    given.append(&mut quick.paths);
    ensure!(
        !given.is_empty(),
        "no picture given; try: batash photo.webp"
    );
    let from_folder = given.iter().any(|p| p.is_dir());
    let inputs = files::expand(&given)?;
    ensure!(
        !inputs.is_empty(),
        "no JPEG, PNG or WebP pictures found there"
    );

    let writes = quick.writes();
    if !writes && quick.find.is_none() {
        quick.detect = true;
    }
    let into_folder = quick.out.as_deref().is_some_and(|out| {
        from_folder || inputs.len() > 1 || out.is_dir() || ends_with_separator(out)
    });
    if let Some(out) = quick.out.as_deref().filter(|_| into_folder) {
        ensure!(
            !out.is_file(),
            "{} is a file, but several pictures need a folder",
            out.display()
        );
    }

    let look = Look::new();
    let gate = Gate::new(quick.limits);
    let mut failures = 0;
    for (i, input) in inputs.iter().enumerate() {
        if i > 0 && !quick.json {
            println!();
        }
        if let Err(error) = process(input, &quick, into_folder, &look, &gate) {
            eprintln!("{} {}: {error:#}", look.bad("failed"), input.display());
            failures += 1;
        }
    }
    if failures > 0 {
        bail!("{failures} of {} pictures failed", inputs.len());
    }
    Ok(())
}

fn ends_with_separator(path: &Path) -> bool {
    path.to_string_lossy()
        .ends_with(['/', std::path::MAIN_SEPARATOR])
}

impl Quick {
    fn changes_pixels(&self) -> bool {
        self.mark.is_some() || !self.transform.is_empty()
    }

    fn writes(&self) -> bool {
        self.remove || self.changes_pixels() || self.out.is_some()
    }

    fn output_path(&self, input: &Path, into_folder: bool, source: Format) -> Result<PathBuf> {
        if let Some(out) = self.out.as_ref().filter(|_| !into_folder) {
            return Ok(out.clone());
        }
        let name = input.file_name().context("not a file name")?;
        if let Some(folder) = &self.out {
            return Ok(folder.join(name));
        }
        let extension = match self.transform.last() {
            Some(Transform::Jpeg(_)) => "jpg".into(),
            Some(Transform::Webp(_)) => "webp".into(),
            _ if self.changes_pixels() => "png".into(),
            _ => input
                .extension()
                .map_or_else(|| extension_of(source).into(), OsString::from),
        };
        let mut name = input.file_stem().context("not a file name")?.to_owned();
        name.push(if self.changes_pixels() {
            ".new."
        } else {
            ".clean."
        });
        name.push(extension);
        Ok(input.with_file_name(name))
    }
}

fn extension_of(format: Format) -> &'static str {
    match format {
        Format::Jpeg => "jpg",
        Format::Png => "png",
        Format::Webp => "webp",
    }
}

fn format_of(path: &Path) -> Result<Format> {
    let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
    match extension.to_str() {
        Some("jpg" | "jpeg") => Ok(Format::Jpeg),
        Some("png") => Ok(Format::Png),
        Some("webp") => Ok(Format::Webp),
        _ => bail!(
            "cannot tell the format of {}; end the name in .jpg, .png or .webp",
            path.display()
        ),
    }
}

fn process(input: &Path, quick: &Quick, into_folder: bool, look: &Look, gate: &Gate) -> Result<()> {
    let source = gate.read(input)?;
    if quick.detect {
        let report = inspect::inspect(input, &source)?;
        if quick.json {
            println!("{}", serde_json::to_string(&report)?);
            return Ok(());
        }
        print_findings(&report, look);
    }
    if !quick.writes() {
        if let Some(key) = quick.find {
            print_search(&decode(&source)?, key, input, look);
        }
        return Ok(());
    }

    let (format, parts) = scan(&source)?;
    let out = quick.output_path(input, into_folder, format)?;
    let target = format_of(&out)?;
    // Fail before the slow work. The write itself checks again.
    ensure!(!out.exists(), "{} already exists", out.display());

    let mut notes = Vec::new();
    let (bytes, done) = if quick.changes_pixels() || target != format {
        if parts.iter().any(|p| p.kind == PartKind::Icc) {
            notes.push("the colour profile is not carried over, so colours may shift".to_owned());
        }
        reencode(input, &source, quick, target, gate)?
    } else {
        ensure!(quick.remove, "nothing to do: add -rm, -t or -mark");
        let outcome = strip_bytes(&source)?;
        if let Some(o) = outcome.lost_orientation {
            notes.push(format!(
                "the removed EXIF told viewers to rotate this picture (orientation {o})"
            ));
        }
        let removed = match outcome.removed.len() {
            0 => "there was no metadata to remove".to_owned(),
            _ => format!(
                "removed {} of metadata; pixels identical",
                size(source.len() - outcome.bytes.len())
            ),
        };
        (outcome.bytes, vec![removed])
    };
    if quick.remove && inspect::origin(&source)?.pixel_watermark {
        notes.push(
            "this file's record mentions a watermark in the pixels; -rm removes metadata only"
                .to_owned(),
        );
    }

    if let Some(dir) = out.parent() {
        fs::create_dir_all(dir)?;
    }
    batash_transforms::write_new(&out, &bytes)
        .with_context(|| format!("cannot write {}", out.display()))?;

    println!(
        "{} {}",
        look.good("saved"),
        look.bold(&out.display().to_string())
    );
    println!("  {} -> {}", size(source.len()), size(bytes.len()));
    for line in done {
        println!("  {line}");
    }
    for note in notes {
        println!("  {} {note}", look.warn("note:"));
    }
    if let Some(key) = quick.find {
        print_search(&decode(&bytes)?, key, &out, look);
    }
    Ok(())
}

/// Applies the requested changes in order and encodes the result.
fn reencode(
    input: &Path,
    source: &[u8],
    quick: &Quick,
    target: Format,
    gate: &Gate,
) -> Result<(Vec<u8>, Vec<String>)> {
    let mut decoder = ImageReader::new(Cursor::new(source))
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut original = decode(source)?;
    // The new file has no EXIF, so the rotation has to be real.
    original.apply_orientation(orientation);
    gate.check_result(input, &original, &quick.transform)?;

    let mut done = Vec::new();
    let mut image = original.clone();
    let mut encoded = None;
    if let Some(key) = quick.mark {
        image = batash_watermark::embed(&image, key, DEFAULT_STRENGTH);
        done.push(format!("hid the test watermark with key {key}"));
    }
    for transform in &quick.transform {
        let seed = transform.is_random().then_some(quick.seed);
        let changed = transform.apply(&image, seed)?;
        image = changed.image;
        encoded = changed.encoded.map(|bytes| (*transform, bytes));
        done.push(match seed {
            Some(seed) => format!("applied {transform} with seed {seed}"),
            None => format!("applied {transform}"),
        });
    }

    let bytes = match (encoded, target) {
        // The last change already produced the wanted file.
        (Some((Transform::Jpeg(_), bytes)), Format::Jpeg)
        | (Some((Transform::Webp(_), bytes)), Format::Webp) => bytes,
        (_, Format::Png) => {
            let mut out = Cursor::new(Vec::new());
            image.write_to(&mut out, ImageFormat::Png)?;
            out.into_inner()
        }
        (_, Format::Jpeg | Format::Webp) => {
            let save = match target {
                Format::Jpeg => Transform::Jpeg(quick.quality),
                _ => Transform::Webp(quick.quality),
            };
            done.push(format!("saved as {save}"));
            save.apply(&image, None)?
                .encoded
                .context("the encoder returned no file")?
        }
    };

    let result = decode(&bytes)?;
    let geometric: Vec<_> = quick
        .transform
        .iter()
        .filter(|t| t.quality_reference() != QualityReference::Direct)
        .collect();
    let (a, b) = match geometric[..] {
        [] => (
            std::borrow::Cow::Borrowed(&original),
            std::borrow::Cow::Borrowed(&result),
        ),
        [one] => one.align(&original, &result),
        _ => return Ok((bytes, done)), // no single way to line them up
    };
    let quality = compare(&a, &b)?;
    done.push(if quality.identical {
        "quality: pixels identical".to_owned()
    } else {
        let ssim = quality
            .ssim
            .map_or(String::new(), |s| format!(", SSIM {s:.3}"));
        format!("quality: PSNR {:.1} dB{ssim}", quality.psnr)
    });
    Ok((bytes, done))
}

fn print_search(image: &DynamicImage, key: u64, path: &Path, look: &Look) {
    let score = Detector::new(&Plane::luma(image)).score(key);
    let verdict = if score > DEFAULT_THRESHOLD {
        look.good("FOUND")
    } else {
        look.warn("not found")
    };
    println!(
        "{verdict} test watermark, key {key}, in {} (score {score:.1}, needs {DEFAULT_THRESHOLD})",
        path.display()
    );
}

fn print_findings(r: &inspect::Report, look: &Look) {
    let format = match r.format {
        Format::Jpeg => "JPEG",
        Format::Png => "PNG",
        Format::Webp => "WebP",
    };
    println!(
        "{}  {format}, {}x{}, {}",
        look.bold(&r.path),
        r.width,
        r.height,
        size(r.byte_size)
    );
    let found = |name: &str, detail: &str| {
        println!("  {} {:<20} {detail}", look.warn("!"), name);
    };

    if r.origin.ai_generated {
        found("AI-generated", "the file says so itself");
    }
    for name in &r.origin.generator_settings {
        found("generator settings", &format!("stored as \"{name}\""));
    }
    if r.origin.pixel_watermark {
        found("pixel watermark", "the file says one was added");
    }
    for step in &r.origin.history {
        println!("      \"{step}\"");
    }
    let exif = r.exif.as_ref();
    if exif.is_some_and(|e| e.has_gps) {
        found("location", "GPS data is stored in this file");
    }

    let mut kinds: Vec<(PartKind, usize)> = Vec::new();
    for e in r.embedded.iter().filter(|e| e.kind.is_metadata()) {
        match kinds.iter_mut().find(|(kind, _)| *kind == e.kind) {
            Some((_, bytes)) => *bytes += e.bytes,
            None => kinds.push((e.kind, e.bytes)),
        }
    }
    for (kind, bytes) in &kinds {
        let mut detail = size(*bytes);
        if let Some(e) = exif.filter(|_| *kind == PartKind::Exif) {
            for value in [&e.camera, &e.software].into_iter().flatten() {
                let value: String = value.chars().filter(|c| !c.is_control()).take(60).collect();
                detail += &format!(", {value}");
            }
            if e.has_thumbnail {
                detail += ", thumbnail";
            }
        }
        if *kind == PartKind::C2pa {
            detail += ", signature not checked";
        }
        found(&kind.to_string(), &detail);
    }

    if r.wrong_name {
        found("wrong name", &format!("this is really a {format} file"));
    }
    for h in r.hidden.iter().take(inspect::MOST_SHOWN) {
        let name = match h.kind {
            HiddenKind::File => "hidden file",
            HiddenKind::Script => "suspicious text",
            HiddenKind::Unreadable => "unreadable data",
            HiddenKind::Odd => "unusual",
        };
        found(name, &h.to_string());
    }
    if r.hidden.len() > inspect::MOST_SHOWN {
        let more = r.hidden.len() - inspect::MOST_SHOWN;
        found(
            "more",
            &format!("{more} other findings; use -json to see all"),
        );
    }

    if kinds.is_empty() {
        println!("  {} no metadata found", look.good("ok"));
    }
    if !r.origin.ai_generated {
        println!(
            "  {}",
            look.dim("no AI label found, which does not prove it is not AI")
        );
    }
}

fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// Colours, used only when a person is looking at a terminal.
struct Look {
    colour: bool,
}

impl Look {
    fn new() -> Self {
        let wanted = env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
        Self {
            colour: wanted && std::io::stdout().is_terminal(),
        }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.colour {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }

    fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    fn good(&self, text: &str) -> String {
        self.paint("1;32", text)
    }

    fn warn(&self, text: &str) -> String {
        self.paint("1;33", text)
    }

    fn bad(&self, text: &str) -> String {
        self.paint("1;31", text)
    }
}
