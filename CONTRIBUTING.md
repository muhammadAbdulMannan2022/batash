# Contributing to Batash

Thank you for considering a contribution.

## Before starting

- Check existing issues and pull requests.
- Open an issue for substantial features or behavioral changes.
- Keep changes focused and avoid unrelated cleanup.
- Do not commit source images, generated artifacts, secrets, or local drafts.

## Development principles

- Preserve deterministic behavior.
- Never overwrite source images.
- Make quality-gate failures explicit.
- Keep I/O, transforms, metrics, and CLI logic separated.
- Prefer reproducible, open baselines over proprietary methods.
- Add focused tests for parsing, determinism, quality gates, and report output.

## Pull requests

Before opening a pull request:

1. Describe the problem and the chosen approach.
2. Add or update relevant tests.
3. Run formatting and the smallest relevant test suite.
4. Update public documentation for user-visible behavior.
5. Confirm that generated artifacts are excluded from the commit.

Pull requests that introduce dependencies should explain why existing crates or standard facilities are insufficient.

