//! Decides, by a rules file, which pictures may pass. Made for servers: it never
//! asks a question, and a picture that cannot be checked never passes.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use batash_metrics::sha256_hex;
use batash_transforms::{
    Format, HiddenKind, PartKind, Record, ScanError, StripError, decode, exif_summary,
    origin_claims, records, scan, strip_where, write_new,
};
use serde::{Deserialize, Serialize};

use crate::{
    files::{Name, check_name},
    gate::{Gate, Stopped},
};

const DEFAULT_POLICY: &str = include_str!("../default-policy.toml");

/// Exit code when every picture was checked and at least one was blocked.
/// Errors use 1 and wrong arguments use 2.
const EXIT_BLOCKED: u8 = 3;

/// What to do about a finding, from mildest to strictest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Allow,
    Clean,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LabelRule {
    Allow,
    Block,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    max_file_mb: f64,
    max_megapixels: f64,
    formats: Vec<Format>,
    location: Action,
    hidden_files: Action,
    other_metadata: Action,
    ai_label: LabelRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    /// Accepted; the output is an exact copy.
    Pass,
    /// Accepted after removing something.
    Clean,
    /// Refused by a rule, or not a sound picture.
    Block,
    /// Could not be checked, so not accepted either.
    Error,
}

#[derive(Serialize)]
struct Decision {
    path: String,
    verdict: Verdict,
    reasons: Vec<String>,
    removed: Vec<String>,
    notes: Vec<String>,
    ai_label: bool,
    sha256: Option<String>,
    output: Option<String>,
    output_sha256: Option<String>,
}

/// A picture that may pass, and what was done to it.
struct Accepted {
    bytes: Vec<u8>,
    removed: Vec<String>,
}

/// One thing found in the input folder.
struct Item {
    path: PathBuf,
    /// Where the result goes, below the output folder.
    relative: PathBuf,
    found: Found,
}

enum Found {
    File,
    /// Something that is never opened, and why.
    Refused(&'static str),
    Unreadable(io::Error),
}

pub fn run(paths: &[PathBuf], policy: Option<&Path>, out: &Path, json: bool) -> Result<ExitCode> {
    let policy = load_policy(policy)?;
    let gate = Gate::unattended(policy.max_file_mb, policy.max_megapixels);
    refuse_nested(paths, out)?;
    let mut items = Vec::new();
    for path in paths {
        let name = path.file_name().map_or_else(PathBuf::new, PathBuf::from);
        // The files of a folder go directly into the output folder.
        let relative = if path.is_dir() { PathBuf::new() } else { name };
        collect(path, relative, true, &mut items);
    }
    ensure!(!items.is_empty(), "there are no files to check");

    let mut counts = [0_usize; 4];
    let mut stdout = io::stdout().lock();
    for item in items {
        let decision = decide(item, &policy, &gate, out);
        counts[decision.verdict as usize] += 1;
        if json {
            serde_json::to_writer(&mut stdout, &decision)?;
            writeln!(stdout)?;
        } else {
            print(&mut stdout, &decision)?;
        }
    }
    let [passed, cleaned, blocked, errors] = counts;
    if !json {
        writeln!(
            stdout,
            "\n{passed} passed, {cleaned} cleaned, {blocked} blocked, {errors} could not be checked"
        )?;
    }
    Ok(if errors > 0 {
        ExitCode::FAILURE
    } else if blocked > 0 {
        ExitCode::from(EXIT_BLOCKED)
    } else {
        ExitCode::SUCCESS
    })
}

fn load_policy(path: Option<&Path>) -> Result<Policy> {
    let text = match path {
        Some(path) => {
            fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?
        }
        None => DEFAULT_POLICY.to_owned(),
    };
    let policy: Policy = toml::from_str(&text).context("invalid policy")?;
    for limit in [policy.max_file_mb, policy.max_megapixels] {
        ensure!(
            limit > 0.0 && limit.is_finite(),
            "invalid policy: limits must be above 0"
        );
    }
    ensure!(
        !policy.formats.is_empty(),
        "invalid policy: no format is allowed"
    );
    Ok(policy)
}

/// An output folder inside an input folder would be checked as input next time.
fn refuse_nested(inputs: &[PathBuf], out: &Path) -> Result<()> {
    let out = std::path::absolute(out)?;
    let existing = out
        .ancestors()
        .find(|p| p.exists())
        .context("the output folder has no existing parent")?;
    let real = existing
        .canonicalize()?
        .join(out.strip_prefix(existing).unwrap_or(Path::new("")));
    for input in inputs.iter().filter(|p| p.is_dir()) {
        ensure!(
            !real.starts_with(input.canonicalize()?),
            "the output folder must not be inside the input folder {}",
            input.display()
        );
    }
    Ok(())
}

/// Lists everything below `path`. Nothing is skipped: whatever is not a plain
/// file gets an entry that says why it was refused.
fn collect(path: &Path, relative: PathBuf, top: bool, items: &mut Vec<Item>) {
    let found = match fs::symlink_metadata(path) {
        Err(error) => Found::Unreadable(error),
        // A link inside an upload folder could point at any file on the system.
        // One that the user typed is their own choice only if it is a folder.
        Ok(info) if info.is_symlink() && !(top && path.is_dir()) => {
            Found::Refused("it is a link to another place")
        }
        Ok(_) if path.is_dir() => match fs::read_dir(path).and_then(Iterator::collect) {
            Err(error) => Found::Unreadable(error),
            Ok(entries) => {
                let mut entries: Vec<fs::DirEntry> = entries;
                entries.sort_by_key(fs::DirEntry::file_name);
                for entry in entries {
                    collect(
                        &entry.path(),
                        relative.join(entry.file_name()),
                        false,
                        items,
                    );
                }
                return;
            }
        },
        Ok(info) if info.is_file() => Found::File,
        Ok(_) => Found::Refused("it is not a regular file"),
    };
    items.push(Item {
        path: path.to_owned(),
        relative,
        found,
    });
}

fn decide(item: Item, policy: &Policy, gate: &Gate, out: &Path) -> Decision {
    let mut decision = Decision {
        path: item.path.display().to_string(),
        verdict: Verdict::Error,
        reasons: Vec::new(),
        removed: Vec::new(),
        notes: Vec::new(),
        ai_label: false,
        sha256: None,
        output: None,
        output_sha256: None,
    };
    match item.found {
        Found::File => {}
        Found::Refused(reason) => {
            decision.verdict = Verdict::Block;
            decision.reasons.push(reason.to_owned());
            return decision;
        }
        Found::Unreadable(error) => {
            decision.reasons.push(error.to_string());
            return decision;
        }
    }

    let result = gate
        .read(&item.path)
        .and_then(|source| {
            decision.sha256 = Some(sha256_hex(&source));
            check(&source, policy, &mut decision)
        })
        .and_then(|accepted| {
            let Some(accepted) = accepted else {
                return Ok(());
            };
            let path = out.join(&item.relative);
            fs::create_dir_all(path.parent().unwrap_or(out))?;
            write_new(&path, &accepted.bytes)
                .with_context(|| format!("cannot write {}", path.display()))?;
            decision.verdict = if accepted.removed.is_empty() {
                Verdict::Pass
            } else {
                Verdict::Clean
            };
            decision.removed = accepted.removed;
            decision.output = Some(path.display().to_string());
            decision.output_sha256 = Some(sha256_hex(&accepted.bytes));
            Ok(())
        });
    if let Err(error) = result {
        let (verdict, reasons) = explain(&error);
        decision.verdict = verdict;
        decision.reasons = reasons;
        decision.notes.clear();
    }
    decision
}

/// A fault in the picture blocks it. Anything else is an error on our side.
fn explain(error: &anyhow::Error) -> (Verdict, Vec<String>) {
    if let Some(stopped) = error.downcast_ref::<Stopped>() {
        return (Verdict::Block, stopped.problems.clone());
    }
    let damaged = |detail: String| {
        (
            Verdict::Block,
            vec![format!("it is damaged or not a real picture: {detail}")],
        )
    };
    match error.downcast_ref::<ScanError>() {
        Some(ScanError::UnsupportedFormat(what)) => {
            let mut reason = "it is not a JPEG, PNG or WebP picture".to_owned();
            if let Some(what) = what {
                reason += &format!("; it looks like {what}");
            }
            return (Verdict::Block, vec![reason]);
        }
        Some(other) => return damaged(other.to_string()),
        None => {}
    }
    if let Some(error) = error.downcast_ref::<image::ImageError>() {
        return damaged(error.to_string());
    }
    if let Some(StripError::Scan(_) | StripError::Decode(_)) = error.downcast_ref::<StripError>() {
        return damaged(error.to_string());
    }
    (Verdict::Error, vec![format!("{error:#}")])
}

/// Applies the policy. Returns `None`, with reasons, for a blocked picture.
fn check(source: &[u8], policy: &Policy, decision: &mut Decision) -> Result<Option<Accepted>> {
    let (format, parts) = scan(source)?;
    if !policy.formats.contains(&format) {
        decision
            .reasons
            .push(format!("{format:?} pictures are not allowed").to_lowercase());
    }
    let origin = origin_claims(source, format, &parts);
    decision.ai_label = origin.ai_generated;
    if origin.ai_generated && policy.ai_label == LabelRule::Block {
        decision
            .reasons
            .push("it is labelled as AI-generated".to_owned());
    }

    match check_name(Path::new(&decision.path), format) {
        Name::Fine => {}
        Name::OtherPicture => decision.notes.push(format!(
            "the name does not fit: this is really a {} file",
            format!("{format:?}").to_uppercase()
        )),
        // Saved as "x.php", even a real picture could be run by a web server.
        Name::NotAPicture => decision
            .reasons
            .push("its name does not end like a picture".to_owned()),
    }

    // Each record is judged once and as a whole, so that all its parts share
    // one fate.
    let mut actions = vec![Action::Allow; parts.len()];
    for record in records(source, format, &parts) {
        let (action, reason) = judge(&record, policy);
        if action == Action::Block && !decision.reasons.contains(&reason) {
            decision.reasons.push(reason);
        }
        for part in record.parts {
            actions[part] = action;
        }
    }
    if !decision.reasons.is_empty() {
        decision.verdict = Verdict::Block;
        return Ok(None);
    }
    // The index of attached pictures is wrong once those are gone.
    let drops_attached = parts
        .iter()
        .zip(&actions)
        .any(|(p, a)| p.kind == PartKind::Trailing && *a == Action::Clean);
    for (part, action) in parts.iter().zip(&mut actions) {
        if drops_attached && part.kind == PartKind::MultiPicture {
            *action = Action::Clean;
        }
    }

    if actions.iter().all(|a| *a == Action::Allow) {
        decode(source)?; // a picture that cannot be opened must not pass
        return Ok(Some(Accepted {
            bytes: source.to_vec(),
            removed: Vec::new(),
        }));
    }
    let mut next = actions.iter();
    let outcome = strip_where(source, |_| next.next() == Some(&Action::Clean))?;
    if origin.ai_generated {
        let (format, parts) = scan(&outcome.bytes)?;
        if !origin_claims(&outcome.bytes, format, &parts).ai_generated {
            decision.notes.push(
                "the original is labelled as AI-generated; the cleaned copy lost that label"
                    .to_owned(),
            );
        }
    }
    if let Some(orientation) = outcome.lost_orientation {
        decision.notes.push(format!(
            "the removed EXIF told viewers to rotate this picture (orientation {orientation})"
        ));
    }
    let mut removed: Vec<String> = Vec::new();
    for part in &outcome.removed {
        let name = part.kind.to_string();
        if !removed.contains(&name) {
            removed.push(name);
        }
    }
    Ok(Some(Accepted {
        bytes: outcome.bytes,
        removed,
    }))
}

/// The strictest rule that applies to one record, and its reason.
fn judge(record: &Record, policy: &Policy) -> (Action, String) {
    let hidden = record
        .hidden()
        .into_iter()
        .find(|h| h.kind != HiddenKind::Odd);
    if record.kind == PartKind::Trailing {
        let length = record.data.as_deref().map_or(0, <[u8]>::len);
        let what = hidden.map_or(String::new(), |h| format!(", including {}", h.what));
        let reason = format!("{length} bytes are attached after the picture{what}");
        return (policy.hidden_files, reason);
    }
    if !record.kind.is_metadata() {
        return match hidden {
            Some(hidden) if policy.hidden_files != Action::Allow => (
                Action::Block,
                format!("there is {hidden}, which cannot be removed"),
            ),
            _ => (Action::Allow, String::new()),
        };
    }
    let mut strictest = (
        policy.other_metadata,
        format!("it contains metadata: {}", record.kind),
    );
    // On a tie the more specific reason wins.
    if let Some(reason) = location(record)
        && policy.location >= strictest.0
    {
        strictest = (policy.location, reason.to_owned());
    }
    if let Some(hidden) = hidden
        && policy.hidden_files >= strictest.0
    {
        strictest = (policy.hidden_files, format!("there is {hidden}"));
    }
    strictest
}

/// Why a record must be treated as containing a location, if it must.
fn location(record: &Record) -> Option<&'static str> {
    const FOUND: &str = "it contains a GPS location";
    let Some(data) = record.data.as_deref() else {
        return Some("it has compressed text that cannot be read, so it may contain a location");
    };
    if record.kind == PartKind::Exif {
        match exif_summary(data) {
            Some(summary) if summary.has_gps => return Some(FOUND),
            Some(_) => {}
            None => return Some("its EXIF cannot be read, so it may contain a location"),
        }
    }
    // Some programs store whole EXIF blocks as numbers in PNG text.
    if record.kind == PartKind::Text && data.starts_with(b"Raw profile type ") {
        return Some("it has a copied metadata block, which may contain a location");
    }
    // XMP and origin records spell the field names out.
    ["gpslatitude", "gpslongitude"]
        .iter()
        .any(|name| record.mentions(name))
        .then_some(FOUND)
}

fn print(out: &mut impl Write, d: &Decision) -> io::Result<()> {
    let verdict = match d.verdict {
        Verdict::Pass => "PASS ",
        Verdict::Clean => "CLEAN",
        Verdict::Block => "BLOCK",
        Verdict::Error => "ERROR",
    };
    // Names and messages can come from strangers. Line breaks or terminal codes
    // in them could fake a result.
    let safe = |text: &str| -> String {
        text.chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .collect()
    };
    writeln!(out, "{verdict}  {}", safe(&d.path))?;
    for reason in &d.reasons {
        writeln!(out, "         {}", safe(reason))?;
    }
    if !d.removed.is_empty() {
        writeln!(out, "         removed {}", d.removed.join(", "))?;
    }
    for note in &d.notes {
        writeln!(out, "         note: {note}")?;
    }
    Ok(())
}
