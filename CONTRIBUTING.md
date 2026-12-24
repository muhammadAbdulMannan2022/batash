<p align="center"><img src="assets/icon.svg" alt="" width="120"></p>
<h1 align="center">Contributing to Batash</h1>
<p align="center">Code, test photos, bug reports, clearer words: every kind of help counts.</p>

## Pick your way in

| You want to… | Start here |
|---|---|
| Report a bug | [Open a bug report](https://github.com/muhammadAbdulMannan2022/batash/issues/new?template=bug.yml) |
| Suggest a feature | [Share an idea](https://github.com/muhammadAbdulMannan2022/batash/issues/new?template=idea.yml) before writing a lot of code |
| Fix something small | Go straight to a pull request |
| Report a security problem | Follow [SECURITY.md](SECURITY.md), not a public issue |
| Understand the code | Read [How Batash works](docs/how-it-works.md) |

## Get it running

You need [Rust](https://rustup.rs) 1.88 or later and a C compiler.

```sh
git clone https://github.com/muhammadAbdulMannan2022/batash
cd batash
cargo run -- photo.webp
```

## Where things live

| Folder | What is inside |
|---|---|
| [crates/lab-cli](crates/lab-cli) | The `batash` command. The short flags are in `quick.rs`, the size limits in `gate.rs`, and the upload rules in `guard.rs` |
| [crates/transforms](crates/transforms) | Finding and removing metadata; noise, blur, crop, JPEG and more |
| [crates/watermark](crates/watermark) | The open test watermark |
| [crates/metrics](crates/metrics) | Picture quality and fingerprints |

## Before you open a pull request

Run the same checks as our CI:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Then make sure that:

- [ ] The description says what the problem was and how you solved it.
- [ ] New behavior has a test.
- [ ] The README or guide is updated if people will notice the change.
- [ ] No photos, results, secrets or local drafts are in the commit.
- [ ] Any new dependency comes with a reason why existing ones are not enough.

Keep each pull request to one topic. It gets reviewed faster.

## Rules the code lives by

1. **Never touch the original.** Source pictures are only read, and existing files are never overwritten.
2. **Same input, same result.** Anything random takes a seed.
3. **Fail out loud.** A broken quality limit or a failed check is reported, never hidden.
4. **Stay honest.** Do not claim more than was measured. Removing metadata is not removing a watermark.
5. **Stay open.** Use methods that anyone can read and repeat, not closed ones.
6. **Keep the parts apart.** Files, transforms, measurements and the command line each have their own place.

## Looking for a challenge?

- Make the test watermark survive **cropping** and **resizing**.
- Let `sweep` test **combined changes**, such as resize and then JPEG.
- Try Batash on **Windows or macOS** and tell us what breaks.
- Add another picture format, such as **AVIF**.

By taking part, you agree to follow our [Code of Conduct](CODE_OF_CONDUCT.md). Contributions are released under the [MIT License](LICENSE).
