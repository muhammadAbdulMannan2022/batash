<p align="center">
  <img src="assets/Untitled.webp" alt="Batash — Image Forensics & Signal Lab" width="480">
</p>

Batash is a deterministic Rust laboratory for inspecting invisible image signals, stripping container metadata, and benchmarking the trade-off among image quality, robustness, and file size.

## Purpose

Batash provides a reproducible local CLI harness for:

- Inspecting image dimensions, channels, container metadata, and frequency characteristics.
- Creating metadata-stripped copies without modifying original images.
- Evaluating open, reproducible watermarking baselines.
- Applying budgeted pixel, geometric, and re-encoding transforms.
- Recording quality-vs-robustness experiments as JSONL or CSV.

This project does not attempt proprietary watermark key recovery or guarantee removal of closed proprietary signals.

## Planned workspace

The Rust workspace is planned as three crates:

- `crates/metrics` - PSNR, SSIM, MS-SSIM, spectral statistics, and hash utilities.
- `crates/transforms` - Metadata stripping, pixel perturbations, filters, and re-encoding.
- `crates/lab-cli` - The `inspect`, `sweep`, and `pareto` commands.

## CLI concept

```text
batash inspect <IMAGE>
batash sweep --input <IMAGE_OR_DIRECTORY> --config <CONFIG>
batash pareto --input <RUNS.jsonl>
```

Exact command syntax may change while the project is under development.

## Determinism and safety

- Every randomized transform accepts an explicit PRNG seed.
- Source images are never overwritten.
- Generated files are written to a dedicated artifact directory.
- Transform runs stop at configured PSNR or SSIM quality floors.
- Censored and failed runs are reported rather than silently retried.

## Status

The project is currently in the design and specification phase. Development instructions will be added as the Rust workspace is established.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development expectations.

Please review [SECURITY.md](SECURITY.md) before reporting security concerns.

## License

Batash is available under the [MIT License](LICENSE).

