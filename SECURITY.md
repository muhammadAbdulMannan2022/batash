<p align="center"><img src="assets/icon.svg" alt="" width="120"></p>
<h1 align="center">Security Policy</h1>
<p align="center">Found a weakness? Thank you. Please tell us privately first.</p>

## Report a problem

**[Open a private report](https://github.com/muhammadAbdulMannan2022/batash/security/advisories/new)** through GitHub. Please do not use a public issue until the problem has been assessed.

Include:

- What the problem is and which command or file it affects.
- The steps to reproduce it, with the smallest example you can make.
- What someone could do with it.
- A suggested fix, if you have one.

If a picture is needed to show the problem, attach it only to the private report.

## What counts

| Security problem | Ordinary bug |
|---|---|
| Metadata survives `-rm` while Batash says it is gone | A wrong number in a report |
| An original or existing file gets changed or overwritten | A confusing message |
| A file is written outside the chosen folder | An unsupported format |
| A crafted picture runs code or takes over the terminal | A clear error on a damaged picture |
| A dependency has a known vulnerability that affects Batash | A slow command |

Ordinary bugs belong in [issues](https://github.com/muhammadAbdulMannan2022/batash/issues). If you are not sure, report it privately.

## Supported version

Batash is in early development. Only the latest code on `main` gets security fixes.

## What Batash does not promise

- `-rm` removes metadata. It does **not** remove watermarks in the pixels or anything visible in the picture.
- AI labels and origin records are shown as the file states them. Their signatures are **not** checked.
- The test watermark is for experiments. It does **not** protect or prove ownership.

## Responsible use

Batash is made for privacy, image forensics and controlled experiments. Only process pictures that you are allowed to inspect.
