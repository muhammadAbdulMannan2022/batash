<p align="center"><img src="../assets/icon.svg" alt="" width="120"></p>
<h1 align="center">How Batash works</h1>

Batash answers one question with measurements: **how much can you change a picture before a hidden watermark in it disappears, and how much quality does that cost?**

It hides its own open watermark in a photo, changes the photo in controlled steps, and checks after each step whether the mark is still there and how good the picture still looks.

In our test on 24 photos, the watermark survived every noise, blur and compression step that kept the picture within the quality limits. It failed after every resize and crop, even a 1% one.

## The whole process

![Steps from the photo to the results file](images/pipeline.svg)

`batash sweep` runs all of this for a folder of images. Each kind of change is a *ladder*: a list of steps from weak to strong.

1. **Strip.** Remove hidden metadata from a copy and verify that it is gone.
2. **Mark.** Add the test watermark, using a secret number called the key.
3. **Change.** Apply one step, such as saving as JPEG at quality 75.
4. **Measure.** Compare the result with the marked copy.
5. **Detect.** Look for the watermark using only the key.
6. **Record.** Write one line to the results file. If the quality limit was broken, stop this ladder.

Your original files are only ever read.

## Metadata and watermarks are different things

| | Metadata | Watermark |
|---|---|---|
| Where it is | Beside the pixels, in its own part of the file | In the pixels themselves |
| Examples | Camera details, GPS location, C2PA origin records | The Batash test mark, Google's SynthID |
| What `strip` does | Removes it | Nothing |

`strip` divides a JPEG, PNG or WebP file into labelled pieces and copies only those needed to show the picture. The pixels are not re-encoded, so no quality is lost. The colour profile is kept, because removing it would shift the colours.

Three separate checks then look for leftovers: a different EXIF reader, a search for known metadata markers, and a pixel-by-pixel comparison. If any check fails, nothing is written.

## How the watermark works

![A key becomes small nudges in each block, then a score](images/watermark.svg)

**Adding it.** The picture is cut into blocks of 8×8 pixels. Any block can be described as a mix of simple wave patterns, from smooth to finely detailed; this is the DCT, which JPEG also uses. Batash nudges 15 of the medium patterns slightly up or down. The key decides each direction. The change is too small to notice, at about 48 dB PSNR.

**Finding it.** The detector measures the same 15 patterns in every block and checks whether they lean the way the key says. One block proves nothing, but thousands of blocks leaning the right way cannot be luck.

**The score** says how far the result is from chance, in standard deviations. Without the mark, or with the wrong key, it stays near 0. Batash reports a detection above 5.

![Scores of marked and unmarked photos](images/scores.svg)

This watermark is a measuring tool, not protection. The method is public, and anyone with the key can find or remove the mark.

## How quality is measured

| Measure | What it tells you | Default limit |
|---|---|---|
| PSNR | Average size of the pixel differences, including colour. Higher is better | At least 30 dB |
| SSIM | Whether brightness structure still looks the same. 1 means identical | At least 0.92 |
| MS-SSIM | SSIM at several sizes, closer to viewing from different distances | Recorded only |
| High-frequency change | Whether fine detail or noise was added (+) or lost (−) | Recorded only |

A picture must pass both limits. SSIM ignores colour, so PSNR is there to catch colour shifts.

Here is a real ladder. The step to quality 60 breaks the SSIM limit, so stronger steps are not tried:

![A JPEG ladder stopping at the quality limit](images/ladder.svg)

Without this rule, any watermark could be "removed" by ruining the picture, which would tell us nothing.

Cropped and resized pictures no longer line up with the original. A crop is compared with the same region of the original, so its quality score does not count the part that was cut away. A resized picture is scaled back first, which adds a little blur of its own.

## What we found

![Detection results for every change](images/survival.svg)

These results come from the 24 public [Kodak test photos](https://r0k.us/graphics/kodak/) with the default settings.

- **Noise, blur and compression:** the mark was found in all 481 results that met the quality limits.
- **Resize and crop:** the mark was found in none of the 218 results that met the limits.
- **Uploading:** saving a result once more as JPEG at quality 80 never hid a mark that had been found.

Resize and crop succeed because they move the 8×8 grid, so the detector looks in the wrong places. That is a weakness of this simple watermark, not proof that cropping defeats watermarks in general.

### Which change does the most for the least?

`batash pareto` weighs quality against the watermark score:

![Quality against watermark score for each change](images/tradeoff.svg)

WebP weakens the mark most efficiently. At nearly the same quality (SSIM about 0.95), WebP 80 leaves 41% of the original score and JPEG 80 leaves 69%. Even so, neither hides the mark. For every one of the 24 photos, the lowest score within the limits came from WebP.

Two rules keep this comparison fair:

- **Only changes that passed the limits on every photo are ranked.** A strong change that passes on a few easy photos would otherwise look better than it is.
- **Resize and crop are listed separately,** because their quality is measured differently.

### What these results do not show

- They say nothing about SynthID or any other closed watermark. Batash cannot detect those.
- They cover 24 photos of about 768×512 pixels and one key. Larger pictures have more blocks and usually give higher scores.
- Changes were tested one at a time, not combined.

## Reading the results file

A sweep writes one JSON object per line. These fields matter most:

| Field | Meaning |
|---|---|
| `image_id`, `params` | Which photo, and which step, such as `jpeg:75` |
| `status` | The outcome; see below |
| `baseline_score_before`, `baseline_score_after` | Watermark score before and after the change |
| `score_after_upload` | Score after also saving as JPEG, as a website might |
| `psnr`, `ssim` | Quality compared with the marked copy. An empty `psnr` means identical |
| `byte_delta` | Change in file size compared with the marked copy saved as PNG |
| `seed` | The number that reproduces the random noise |
| `input_sha256`, `output_sha256` | Fingerprints of the original and the result |

The `status` is one of:

- `detected`: quality is fine and the mark was found.
- `not_detected`: quality is fine and the mark was not found.
- `censored`: a quality limit was broken, so the ladder stopped.
- `failed`: the change could not be applied; `error` says why.

## Why you can repeat a result

- Random noise comes from a seed. Each step's seed is worked out from the main seed, the photo and the step.
- Results are written in a fixed order, so using 1 thread or 12 gives the same file, byte for byte.
- Each line records the settings that produced it, and existing files are never overwritten.

This holds for the same program on the same computer. A different processor may round some decimals differently.

## How the code is organised

![The four crates and their connections](images/crates.svg)

| Folder | Start reading at |
|---|---|
| [crates/lab-cli](../crates/lab-cli) | [sweep.rs](../crates/lab-cli/src/sweep.rs) for the full process, [pareto.rs](../crates/lab-cli/src/pareto.rs) for the summary, [quick.rs](../crates/lab-cli/src/quick.rs) for the short form |
| [crates/transforms](../crates/transforms) | [container.rs](../crates/transforms/src/container.rs) for metadata, [origin.rs](../crates/transforms/src/origin.rs) for AI labels, [hidden.rs](../crates/transforms/src/hidden.rs) for hidden files and scripts, [transform.rs](../crates/transforms/src/transform.rs) for the changes |
| [crates/watermark](../crates/watermark) | [lib.rs](../crates/watermark/src/lib.rs) for the whole watermark |
| [crates/metrics](../crates/metrics) | [quality.rs](../crates/metrics/src/quality.rs) for PSNR and SSIM |

## Try it

For everyday use there is a short form that can do several things at once:

```sh
# What is hidden in this file? Then save a copy without metadata
batash -d -rm -in photo.webp -out clean.webp

# Hide the test mark, save as JPEG 60, and look for the mark again
batash -mark 42 -t jpeg:60 -find 42 photo.webp
```

`-d` also reports what a file says about its own origin, such as an AI label or a declared watermark. These are claims: Batash does not check their signatures.

The lab commands give full control:

```sh
cargo build --release

# What is in this file?
./target/release/batash inspect photo.webp

# Copy without metadata, saved in artifacts/
./target/release/batash strip photo.webp

# Check that the detector works on your photos
./target/release/batash calibrate samples/

# Run the full experiment; results go to artifacts/runs.jsonl
./target/release/batash sweep samples/

# Summarise the results, and save them for a spreadsheet
./target/release/batash pareto artifacts/runs.jsonl --csv artifacts/runs.csv
```

To change the limits or the steps, copy [default-sweep.toml](../crates/lab-cli/default-sweep.toml), edit it and pass it with `--config`.
