<p align="center">
  <img src="assets/Untitled.webp" alt="Batash — Image Forensics & Signal Lab" width="480">
</p>

Batash is a deterministic Rust laboratory for inspecting invisible image signals, stripping container metadata, and benchmarking the trade-off among image quality, robustness, and file size.

**[How Batash works](docs/how-it-works.md)** explains the whole system with diagrams and results.

## Purpose

Batash provides a reproducible local CLI harness for:

- Inspecting image dimensions, channels, container metadata, and frequency characteristics.
- Creating metadata-stripped copies without modifying original images.
- Evaluating open, reproducible watermarking baselines.
- Applying budgeted pixel, geometric, and re-encoding transforms.
- Recording quality-vs-robustness experiments as JSONL or CSV.

This project does not attempt proprietary watermark key recovery or guarantee removal of closed proprietary signals.

## Usage

Requires a recent stable Rust toolchain (1.88 or later) and a C compiler, which builds the WebP encoder.

```sh
cargo build --release

# Properties, embedded metadata and frequency profile (add --json for JSON)
./target/release/batash inspect photo.webp

# Metadata-free copy in artifacts/photo.clean.webp
./target/release/batash strip photo.webp

# PSNR, SSIM, MS-SSIM and high-frequency change between two same-size images
./target/release/batash compare original.png changed.png

# Apply one repeatable change and report the quality lost
./target/release/batash transform photo.webp --apply jpeg:75
./target/release/batash transform photo.webp --apply rgb-jitter:4 --seed 1

# Embed the open test watermark, then look for it
./target/release/batash embed photo.webp --key 42
./target/release/batash detect artifacts/photo.marked.png --key 42

# Measure how well the detector separates marked and clean images
./target/release/batash calibrate samples/

# Test how well the watermark survives; results go to artifacts/runs.jsonl
./target/release/batash sweep samples/

# Summarize the results and export them as CSV
./target/release/batash pareto artifacts/runs.jsonl --csv artifacts/runs.csv
```

JPEG, PNG and WebP are supported. `strip` removes EXIF, XMP, C2PA/JUMBF, IPTC, text, unrecognized blocks and appended data. It copies the remaining bytes unchanged, so pixels are not re-encoded, and it keeps the color profile. C2PA manifests are detected, but their signatures are not validated.

Stripping metadata does not affect watermarks carried in the pixels.

## Workspace

- `crates/metrics` - Hashes, spectral statistics, PSNR, SSIM and MS-SSIM.
- `crates/transforms` - Metadata scanning and stripping, plus noise, blur, resize, crop, JPEG and WebP transforms.
- `crates/lab-cli` - The `batash` command.
- `crates/watermark` - An open spread-spectrum DCT watermark and its detector.

The watermark is a measuring baseline, not a security feature: anyone with the key can detect or remove it, and it does not survive cropping or resizing. Results for it say nothing about closed systems such as SynthID.

## Determinism and safety

- Every randomized transform accepts an explicit PRNG seed.
- Source images are never overwritten.
- Generated files are written to a dedicated artifact directory.
- Transform runs stop at configured PSNR or SSIM quality floors.
- Censored and failed runs are reported rather than silently retried.

## Status

Early development. All planned commands work; output formats may still change.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development expectations.

Please review [SECURITY.md](SECURITY.md) before reporting security concerns.

## License

Batash is available under the [MIT License](LICENSE).

