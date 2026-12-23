use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

mod inspect;
mod strip;

/// Image forensics and watermark robustness lab.
#[derive(Parser)]
#[command(version)]
struct Cli {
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
    /// Write a copy without metadata, leaving the pixels and the original as they are
    Strip {
        #[arg(required = true)]
        images: Vec<PathBuf>,
        #[arg(long, default_value = "artifacts")]
        out_dir: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Inspect { images, json } => {
            images.iter().try_for_each(|path| inspect::run(path, json))
        }
        Command::Strip { images, out_dir } => images
            .iter()
            .try_for_each(|path| strip::run(path, &out_dir)),
    }
}
