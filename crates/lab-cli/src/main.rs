use std::{path::PathBuf, process::ExitCode};

use anyhow::{Result, ensure};
use batash_transforms::Transform;
use batash_watermark::{DEFAULT_STRENGTH, DEFAULT_THRESHOLD};
use clap::{CommandFactory, Parser, Subcommand};

mod calibrate;
mod compare;
mod files;
mod gate;
mod guard;
mod inspect;
mod pareto;
mod quick;
mod strip;
mod sweep;
mod transform;
mod watermark;

/// See what is hidden in a picture, remove it, and test invisible watermarks.
#[derive(Parser)]
#[command(name = "batash", version, after_help = quick::HELP)]
struct Cli {
    #[command(flatten)]
    limits: gate::Limits,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Report an image's properties, embedded metadata and frequency profile
    Inspect {
        #[arg(required = true)]
        images: Vec<PathBuf>,
        /// Print one JSON object per image
        #[arg(long)]
        json: bool,
    },
    /// Measure how far an image is from a reference of the same size
    Compare {
        reference: PathBuf,
        image: PathBuf,
        /// Print a JSON object
        #[arg(long)]
        json: bool,
    },
    /// Write a copy without metadata, leaving the pixels and the original as they are
    Strip {
        #[arg(required = true)]
        images: Vec<PathBuf>,
        #[arg(long, default_value = "artifacts")]
        out_dir: PathBuf,
    },
    /// Write a changed copy and report how much quality it lost
    Transform {
        image: PathBuf,
        /// The change and its strength: rgb-jitter:N, alpha-noise:OPACITY,
        /// edge-noise:OPACITY,
        /// blur:SIGMA, jpeg:QUALITY, webp:QUALITY, resize:SCALE or crop:FRACTION
        #[arg(long)]
        apply: Transform,
        /// Required by rgb-jitter, alpha-noise and edge-noise
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long, default_value = "artifacts")]
        out_dir: PathBuf,
    },
    /// Test how well the watermark survives increasingly strong changes
    ///
    /// Each kind of change is applied in steps, weakest first, and stops at the
    /// first step that breaks the quality limits. Results go to a JSONL file.
    Sweep {
        /// Unmarked images, or directories of them
        #[arg(required = true)]
        images: Vec<PathBuf>,
        /// TOML settings; the built-in ones are used without this
        #[arg(long)]
        config: Option<PathBuf>,
        /// Results file, which must not exist yet
        #[arg(long, default_value = "artifacts/runs.jsonl")]
        out: PathBuf,
        /// Threads to use; fewer need less memory [default: all cores]
        #[arg(long, default_value_t = 0, hide_default_value = true)]
        jobs: usize,
    },
    /// Summarise a sweep: which changes weaken the watermark most for the
    /// least quality lost
    Pareto {
        /// Results file written by `sweep`
        runs: PathBuf,
        /// Also save every result as CSV; the file must not exist yet
        #[arg(long)]
        csv: Option<PathBuf>,
        /// Print a JSON object
        #[arg(long)]
        json: bool,
    },
    /// Pass, clean or block pictures by your rules, without asking anything
    ///
    /// Only accepted pictures are written to the output folder. The exit code is
    /// 0 if all were accepted, 3 if some were blocked, and 1 if some could not
    /// be checked.
    Guard {
        /// Files or folders. Everything inside a folder is checked
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// TOML rules; the built-in ones are used without this
        #[arg(long)]
        policy: Option<PathBuf>,
        /// Folder for the accepted pictures
        #[arg(long)]
        out: PathBuf,
        /// Print one JSON object per file
        #[arg(long)]
        json: bool,
    },
    /// Write an 8-bit PNG copy carrying the open test watermark
    Embed {
        image: PathBuf,
        #[arg(long)]
        key: u64,
        /// Amplitude in 8-bit brightness steps
        #[arg(long, default_value_t = DEFAULT_STRENGTH)]
        strength: f64,
        #[arg(long, default_value = "artifacts")]
        out_dir: PathBuf,
    },
    /// Look for the open test watermark
    Detect {
        image: PathBuf,
        #[arg(long)]
        key: u64,
        /// Scores above this count as detected; `calibrate` suggests a value
        #[arg(long, default_value_t = DEFAULT_THRESHOLD)]
        threshold: f64,
    },
    /// Measure how well the detector separates marked images from clean ones
    ///
    /// Every second image is held out: it plays no part in choosing the
    /// threshold and is only used to test it.
    Calibrate {
        /// Unmarked images, or directories of them
        #[arg(required = true)]
        images: Vec<PathBuf>,
        #[arg(long, default_value_t = 42)]
        key: u64,
        #[arg(long, default_value_t = DEFAULT_STRENGTH)]
        strength: f64,
        /// Wrong keys to try on each clean image
        #[arg(long, default_value_t = 1000)]
        null_keys: u64,
        /// False-positive rate to aim for
        #[arg(long, default_value_t = 0.001)]
        fpr: f64,
        /// Print a JSON object
        #[arg(long)]
        json: bool,
    },
}

fn main() -> Result<ExitCode> {
    let args = quick::with_long_flags(std::env::args_os().collect());
    let command = Cli::command();
    let names: Vec<&str> = command.get_subcommands().map(|c| c.get_name()).collect();
    if args.len() == 1 {
        println!("{}\n\nMore commands: batash --help", quick::HELP);
        return Ok(ExitCode::SUCCESS);
    }
    if quick::matches(&args, &names) {
        quick::run(args)?;
        return Ok(ExitCode::SUCCESS);
    }
    let cli = Cli::parse_from(args);
    let gate = &gate::Gate::new(cli.limits);
    match cli.command {
        Command::Guard {
            paths,
            policy,
            out,
            json,
        } => {
            ensure!(
                !cli.limits.are_given(),
                "guard takes its limits from the policy file, and nothing can force it"
            );
            return guard::run(&paths, policy.as_deref(), &out, json);
        }
        Command::Inspect { images, json } => images
            .iter()
            .try_for_each(|path| inspect::run(path, json, gate)),
        Command::Compare {
            reference,
            image,
            json,
        } => compare::run(&reference, &image, json, gate),
        Command::Strip { images, out_dir } => images
            .iter()
            .try_for_each(|path| strip::run(path, &out_dir, gate)),
        Command::Transform {
            image,
            apply,
            seed,
            out_dir,
        } => transform::run(&image, apply, seed, &out_dir, gate),
        Command::Sweep {
            images,
            config,
            out,
            jobs,
        } => sweep::run(&images, config.as_deref(), &out, jobs, gate),
        Command::Pareto { runs, csv, json } => pareto::run(&runs, csv.as_deref(), json),
        Command::Embed {
            image,
            key,
            strength,
            out_dir,
        } => watermark::embed(&image, key, strength, &out_dir, gate),
        Command::Detect {
            image,
            key,
            threshold,
        } => watermark::detect(&image, key, threshold, gate),
        Command::Calibrate {
            images,
            key,
            strength,
            null_keys,
            fpr,
            json,
        } => {
            let settings = calibrate::Settings {
                key,
                strength,
                null_keys,
                false_positive_rate: fpr,
            };
            calibrate::run(&images, &settings, json, gate)
        }
    }?;
    Ok(ExitCode::SUCCESS)
}
