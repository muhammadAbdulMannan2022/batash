<p align="center">
  <img src="assets/banner.svg" alt="Batash: Image Forensics & Signal Lab" width="860">
</p>

<h3 align="center">See what your pictures are hiding.</h3>

<p align="center">
  <a href="https://github.com/muhammadAbdulMannan2022/batash/actions/workflows/ci.yml"><img src="https://github.com/muhammadAbdulMannan2022/batash/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3fe0ff" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/made%20with-Rust-ff8a5c" alt="Made with Rust">
  <img src="https://img.shields.io/badge/runs-100%25%20offline-8dffd9" alt="Runs offline">
</p>

Your photos can carry your location, your camera details, and a record of the AI that made them. **Batash shows you what is in there, removes the metadata without touching a single pixel, and lets you test how tough invisible watermarks really are.**

One command. No account, no upload: everything runs on your computer.

<p align="center">
  <img src="assets/demo.svg" alt="Batash finds AI labels and metadata in a photo, removes the metadata, then tests a watermark" width="860">
</p>

## Install

You need [Rust](https://rustup.rs) 1.88 or later and a C compiler.

```sh
cargo install --git https://github.com/muhammadAbdulMannan2022/batash batash-cli
```

## Use it

```sh
batash photo.webp                          # what is hidden in this file?
batash -rm photo.webp                      # save a copy without metadata
batash -d -rm -in a.webp -out b.webp       # look, clean, and choose the name
batash -rm -in photos/ -out clean/         # clean a whole folder
batash -in a.png -out b.webp -q 80         # convert
batash -mark 42 -t jpeg:60 -find 42 a.png  # hide a mark, attack it, look for it
```

| Flag | What it does |
|---|---|
| `-d` | Detect metadata, GPS location, AI labels, declared watermarks, and hidden files or scripts |
| `-rm` | Remove metadata. Pixels stay identical |
| `-t CHANGE` | Change the picture: `jpeg:75`, `webp:75`, `blur:1`, `resize:0.5`, `crop:0.1`, `rgb-jitter:4`, `alpha-noise:0.05`, `edge-noise:0.2`. Repeat it to combine changes |
| `-mark KEY` | Hide Batash's open test watermark, using a number as the key |
| `-find KEY` | Look for that watermark |
| `-in`, `-out` | Files or folders. Without `-out`, the new file goes beside the original |
| `-q N` | JPEG or WebP quality, 1 to 100 |
| `-seed N` | Repeat the same random noise |
| `-json` | Print what `-d` finds as JSON, for scripts |
| `-max-mb N`, `-max-mp N` | Stop at files over N megabytes (50) or pictures over N megapixels (100) |
| `-force` | Continue past the size limits without asking. It never overwrites files |

JPEG, PNG and WebP are supported. **Your originals are never changed, and existing files are never overwritten.**

## Guard an upload folder

`guard` checks pictures by your rules and never stops to ask, so a server can use it.

```sh
batash guard uploads/ -out clean/                        # built-in rules
batash guard uploads/ -policy company.toml -out clean/   # your rules
```

Each file gets `PASS`, `CLEAN`, `BLOCK` or `ERROR`, with the reason. Only accepted pictures reach `clean/`. The exit code is 0 when all were accepted, 3 when some were blocked, and 1 when some could not be checked. Add `-json` for one result per line.

To write your own rules, start from [default-policy.toml](crates/lab-cli/default-policy.toml). `PASS` means that no rule was broken, not that a file is free of malware.

## Good to know

- **It works offline.** Batash has no networking code. You need the internet only to install it.
- **"Nothing found" does not mean "safe".** Batash recognises common hidden files and scripts, not every trick.
- **Oversized pictures are stopped, not opened.** A tiny file can claim to be a gigantic picture and freeze a computer. Batash shows the problem and asks what to do. In scripts it stops, unless you add `-force`.
- **`-rm` removes metadata, not watermarks in the pixels.** If a file says it carries one, such as Google's SynthID, Batash tells you that it is still there.
- **An AI label is a claim made by the file.** Batash reads it but does not check its signature. A picture without a label can still be AI-made.
- **`-mark` is for experiments, not protection.** Its method is public.

## The lab

Batash also measures how far a picture can be changed before a hidden watermark disappears, and what that costs in quality.

```sh
batash calibrate photos/                                      # can the detector be trusted?
batash sweep photos/                                          # attack the mark, step by step
batash pareto artifacts/runs.jsonl --csv artifacts/runs.csv   # which attacks cost the least?
```

<p align="center">
  <img src="docs/images/tradeoff.svg" alt="Median quality against median watermark score for each change" width="760">
</p>

On 24 test photos, Batash's own watermark survived every noise, blur and compression setting that kept the picture looking good. Resizing or cropping hid it every time. These results are about this simple watermark only.

**[How Batash works](docs/how-it-works.md)** explains everything with diagrams, for beginners too.

**[Security roadmap](docs/security-roadmap.md)** is the plan for turning Batash into a security gate for pictures.

<details>
<summary><strong>All commands</strong></summary>

| Command | What it does |
|---|---|
| `guard` | Pass, clean or block pictures by a rules file |
| `inspect` | Full technical report on a picture |
| `strip` | Metadata-free copies, saved in `artifacts/` |
| `compare` | PSNR, SSIM and MS-SSIM between two pictures |
| `transform` | One repeatable change, with its quality cost |
| `embed`, `detect` | Add or look for the test watermark, with full control |
| `calibrate` | How well the detector separates marked and clean pictures |
| `sweep` | The full robustness experiment |
| `pareto` | Summary, best trade-offs and CSV export |

Run `batash COMMAND --help` for the options.

</details>

## Contributing

Ideas, bug reports and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), please read [SECURITY.md](SECURITY.md) before reporting a security problem, and be kind: we have a [Code of Conduct](CODE_OF_CONDUCT.md).

A great first challenge: **make the watermark survive cropping.**

*Batash (বাতাস) means "wind" in Bengali.* Released under the [MIT License](LICENSE).
