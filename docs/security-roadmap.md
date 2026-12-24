<p align="center"><img src="../assets/icon.svg" alt="" width="120"></p>
<h1 align="center">Security Roadmap</h1>
<p align="center">Turning Batash into a security gate for pictures, one step at a time.</p>

> **Status: this is a plan.** Nothing below works yet unless its box is ticked. Commands are proposals and may change.

## The goal

A company should be able to put Batash between the outside world and its systems, and get a clear answer for every picture:

1. **Is it safe to accept?** Rules, hidden files, malware checks.
2. **Can we make it safe?** Rebuild it from its pixels alone.
3. **Can we trust it?** Signatures that show who sealed it and whether it changed.
4. **Can we trace it?** Hidden IDs that survive ordinary editing.

## How a picture would move through

| Step | What happens | If it goes wrong |
|---|---|---|
| 1. Limit | Check file size and dimensions before decoding | Block |
| 2. Identify | Is it really a JPEG, PNG or WebP? | Block |
| 3. Search | Look for hidden files, scripts and private data | Block or clean, by your rules |
| 4. Scan | Ask YARA and ClamAV, if they are set up | Quarantine |
| 5. Rebuild | Decode the pixels and write a new, clean file | Block if it cannot be decoded |
| 6. Seal | Sign the clean file | Stop and report |
| 7. Log | Record the decision so that it cannot be quietly changed | Stop and report |

## Progress

Work from top to bottom. Each step builds on the ones above it.

**Stage 1: the gate**
- [x] 1. Safe limits
- [x] 2. `guard` and its rules
- [x] 3. Hidden data finder
- [ ] 4. Fuzz testing
- [ ] 5. Safe rebuild

**Stage 2: anti-malware**
- [ ] 6. YARA rules
- [ ] 7. ClamAV
- [ ] 8. Quarantine
- [ ] 9. Hidden message hints

**Stage 3: cryptography**
- [ ] 10. Keys
- [ ] 11. `seal` and `verify`
- [ ] 12. Audit log
- [ ] 13. C2PA signature checks
- [ ] 14. Trusted time
- [ ] 15. Encrypted sharing

**Stage 4: secure watermarks**
- [ ] 16. Survive crop and resize
- [ ] 17. Secret patterns
- [ ] 18. Leak tracing
- [ ] 19. Tamper map

**Stage 5: ready for real use**
- [ ] 20. Sandbox
- [ ] 21. Safe releases
- [ ] 22. Outside review

---

## Who are we defending against?

| Threat | Example | Steps that help |
|---|---|---|
| Accidental leak | An employee posts a photo with GPS inside | 2, 5 |
| Hidden payload | A ZIP file attached to the end of a PNG | 3, 5, 6, 7 |
| Attack on the picture reader | A broken file that crashes or takes over the program | 1, 4, 20 |
| Quiet editing | Someone changes a picture used as evidence | 11, 12, 19 |
| Fake origin | A forged "taken by" or "made by" record | 13 |
| Insider leak | A private picture appears online | 17, 18 |
| Attack on Batash itself | A poisoned library or fake download | 21 |

**Not covered:** deciding whether a picture's *content* is true, detecting every AI image, and protecting a computer that is already infected.

---

## Stage 1: the gate

### 1. Safe limits (done)

A tiny file can claim to be 60,000 × 60,000 pixels and use up all memory. This is called a decompression bomb.

| Limit | Default | Checked | Change it with |
|---|---|---|---|
| File size | 50 MB | Before reading | `-max-mb` |
| Picture size | 100 megapixels | Before decoding | `-max-mp` |
| Data besides the picture | 20 MB | Before decoding | `-force` only |
| Separate parts in the file | 10,000 | While scanning | `-force` only |

- **The user decides.** Batash shows the problem and stops. At a terminal it asks whether to continue, and pressing Enter means no. In a script it stops straight away, unless `-force` is given.
- **`-force` is only about size.** It never allows overwriting.
- **One entrance.** Every command that opens a picture goes through [gate.rs](../crates/lab-cli/src/gate.rs). New commands must use it too.
- **Tested:** a test bomb is refused by every picture command. In a manual check, that took 11 MB of memory.
- **Still open:** there is no time limit yet. That comes with the sandbox (step 20).

### 2. `guard` and its rules

**Done.** `guard` checks files and folders against a rules file. It never asks a question, so a server can use it.

```sh
batash guard uploads/ -out clean/                        # built-in rules
batash guard uploads/ -policy company.toml -out clean/   # your rules
```

The built-in rules are in [default-policy.toml](../crates/lab-cli/default-policy.toml). Copy that file to make your own:

```toml
max_file_mb = 50
max_megapixels = 100
formats = ["jpeg", "png", "webp"]

location = "clean"        # block, clean or allow
hidden_files = "block"
other_metadata = "clean"
ai_label = "allow"        # block or allow
```

| Result | Meaning | Written to `-out` |
|---|---|---|
| `PASS` | Nothing to remove | An exact copy |
| `CLEAN` | Something was removed | The cleaned copy |
| `BLOCK` | A rule refused it, or it is not a sound picture | Nothing |
| `ERROR` | It could not be checked | Nothing |

| Exit code | Meaning |
|---|---|
| 0 | Every picture was accepted |
| 3 | At least one was blocked, and there were no errors |
| 1 | At least one could not be checked, or `guard` could not start |
| 2 | The command was typed wrongly |

- **Rules are strict:** a missing setting or an unknown name is refused, so a typing mistake cannot switch off a check.
- **`ai_label` cannot be `clean`:** the rule is for refusing AI pictures, not for hiding that they are AI. If cleaning other metadata removes the label, the result says so.
- **Links are blocked:** a link inside an upload folder could point at any file on the computer.
- **Output folder:** it cannot be inside an input folder.
- **Known limits:**
  - Cleaning EXIF can remove the instruction to rotate a photo. The result says so.
  - `PASS` means that no rule was broken. It does not mean that the file is safe.

### 3. Hidden data finder

**Done.** A file can be a normal picture and something else at the same time. This is called a polyglot. `-d`, `inspect` and `guard` now look for these:

| Looks for | Example |
|---|---|
| Wrong name | `photo.jpg` that is really a program, or a picture named `shell.php` |
| Attached files | A ZIP, PDF, program or video after the end of the picture |
| Files inside metadata | A program stored in an unknown part |
| Suspicious text | `<script`, `<?php`, `powershell`, also as UTF-16 and inside compressed PNG text |
| Odd structure | Unknown parts, metadata over 1 MB, a second end marker |

In `guard`:

- **`hidden_files` covers what is hidden:** attached data, files and scripts inside metadata, and compressed text that cannot be read. If something sits in a part that the picture needs, `clean` cannot remove it, so the picture is blocked.
- **Names:** a picture whose name ends like something else, such as `.php`, is always blocked. A PNG named `.jpg` only gets a note.
- **Odd structure** is shown by `-d` and `inspect` only.

Known limits:

- It knows common file types and typical words. A disguised or encrypted file is reported only as unknown data, and only where the picture should have none.
- In the compressed pixels it searches only for `<script` and `<?php`, because short signatures appear there by chance.
- An ordinary comment that mentions PowerShell is reported too.

It reported nothing on the 24 Kodak photos and our two AI pictures.

### 4. Fuzz testing

Fuzzing feeds a program huge numbers of broken files to find crashes. It comes early because `guard` will open files from strangers.

- **Use:** `cargo-fuzz` on the scanner, the stripper, the EXIF reader and the origin reader.
- **Why it matters:** in 2023, a bug in the widely used libwebp library (CVE-2023-4863) let a crafted picture attack browsers and many apps. Batash uses libwebp for *writing* WebP files, so it must be kept up to date.
- **Done when:** several hours of fuzzing find no crash, and a short run happens in CI.

### 5. Safe rebuild

Instead of trying to recognise everything bad, keep only what is needed: the pixels. Security products call this content disarm and reconstruction (CDR).

```sh
batash guard uploads/ -rebuild -out clean/
```

- **Build:** decode the picture, then write a completely new file. Offer PNG or lossless WebP when quality must not change.
- **Difference from `-rm`:** `-rm` copies the original compressed pixel data. A rebuild copies none of the original bytes.
- **Watch out:** a rebuild removes attached files and malformed structures. It does not remove messages hidden in the pixel values themselves. Decoding is also the risky moment, so it belongs in the sandbox (step 20).
- **Done when:** every file from step 3 comes out clean and looks the same.

---

## Stage 2: anti-malware

Batash should not become its own antivirus. Good ones exist and are updated daily. Batash should **find what is unusual in pictures, and ask specialists about the rest.**

> **Rules for testing:** never put real malware in this repository. Use harmless files we make ourselves, and the EICAR test string, which antivirus programs detect on purpose. Create EICAR while the test runs, or it will trigger people's antivirus when they download the code. Batash must never run or open anything it finds.

### 6. YARA rules

YARA is the common language for describing malware patterns.

- **Use:** `yara-x`, the Rust version of YARA. Make it an optional feature, because it is large.
- **Build:** `-rules folder/`, applied to the whole file *and* separately to each hidden part.
- **Watch out:** check the licence of any public rule set before including it.
- **Done when:** our own rule finds a harmless test file hidden after a PNG.

### 7. ClamAV

- **Use:** the `clamd` service already running on many servers, through `clamav-client`.
- **Build:** send the file and its extracted parts for scanning.
- **Watch out:** if ClamAV is required but not running, the result is `ERROR`, never `PASS`. Only connect to a local or trusted service, because this sends it the picture.
- **Done when:** an EICAR test file is caught, and stopping ClamAV blocks files instead of letting them through.

### 8. Quarantine

- **Build:** copy blocked files to a locked folder, named by their SHA-256 and without a picture extension, with a small report beside each one.
- **Watch out:** keep the "never change originals" rule. Copy by default; moving a file must be a separate, clearly named choice.
- **Done when:** quarantined files are readable only by their owner and are never executable.

### 9. Hidden message hints

People can hide messages in tiny pixel changes. This is steganography.

- **Build:** statistical checks on the lowest bits of each pixel, reported as a hint with a score.
- **Watch out:** this gives false alarms and misses good hiding methods. It must never block a file on its own, and must never say "nothing is hidden".
- **Done when:** the false alarm rate is measured on real photos and published here.

---

## Stage 3: cryptography

### Which tool for which job

| Question | Tool | Not this |
|---|---|---|
| Is this the same file? | SHA-256 | MD5 or SHA-1 |
| Did *this person* approve it, and is it unchanged? | Ed25519 signature | A plain hash: anyone can make a new one |
| Is it unchanged, between two systems that share a secret? | HMAC-SHA-256 | A hash of the secret and the file joined together |
| Can only the right people open it? | XChaCha20-Poly1305 | Encryption that does not detect changes |
| How do I turn a password into a key? | Argon2id | A plain or fast hash |
| How do I make several keys from one? | HKDF | Using the same key for everything |
| When was it signed? | A trusted timestamp (RFC 3161) | The computer's own clock |

### Rules we do not break

1. **Never invent cryptography.** Use well-known, reviewed libraries.
2. **Random secrets come from the operating system,** not from the seeded generator used in our experiments.
3. **One key, one job.** Signing, encryption and watermarks each get their own.
4. **Never reuse a nonce** with the same encryption key.
5. **Secrets never appear** in command lines, logs, error messages or Git.
6. **Every format has a version number,** so that methods can be replaced later.
7. **If a check fails, stop.** Never continue with a warning.

### 10. Keys

```sh
batash key new newsroom
batash key show newsroom     # prints the public key only
```

- **Use:** `ed25519-dalek` for keys, `argon2` and `chacha20poly1305` to lock the key file with a password, `zeroize` to clear secrets from memory.
- **Build:** each key gets a short fingerprint. Private key files are readable only by their owner.
- **Plan for trouble:** what happens when a key is lost or stolen? We need a way to replace keys and to list the ones no longer trusted.
- **Later:** larger companies will want keys in special hardware or a cloud key service.
- **Done when:** a wrong password reveals nothing, and tests confirm that secrets never reach the output.

### 11. `seal` and `verify`

```sh
batash seal photo.jpg -key newsroom          # writes photo.jpg.seal
batash verify photo.jpg -trust newsroom.pub
```

A seal is a small separate file, so the picture itself does not change. It signs two fingerprints:

| Fingerprint | Shows | Still matches after `-rm`? |
|---|---|---|
| The file | Not a single byte changed | No |
| The pixels, with width, height and colour type | The picture did not change | Yes |

`verify` can then answer precisely: *unchanged*, *same picture but different metadata*, *changed*, or *signed by someone you do not trust*.

- **Watch out:** a seal shows that the holder of a key signed this file. It does not show that the picture is true, or who really took it. The user must say which keys they trust; a key found next to the picture proves nothing.
- **Exact format:** the signed bytes must be defined precisely, with a fixed purpose label such as `batash-seal-v1`. Otherwise a signature could be reused for something else.
- **Done when:** changing any byte of the picture or the seal is detected, and published Ed25519 test vectors pass.

### 12. Audit log

Each line contains the hash of the line before it. Changing an old entry breaks every hash after it.

- **Build:** `guard` writes one line per decision: time, file hash, rule, result and policy version.
- **Watch out:** someone who controls the computer could rewrite the *whole* chain or cut off its end. Sign the newest hash regularly and store it somewhere else.
- **Privacy:** file names can contain personal information, so logging them must be a choice.
- **Done when:** editing, removing or reordering any line is detected.

### 13. C2PA signature checks

Batash currently shows what an origin record *says*. This step checks whether it is genuine.

- **Use:** the official `c2pa` library, as an optional feature.
- **Results:** *valid and trusted*, *valid but unknown signer*, *broken*, or *none*.
- **Watch out:** "valid" means that the record was signed and not altered. It does not mean the picture is true. "None" does not mean the picture is fake, or that it is not AI. Checking online can reveal which picture you are looking at, so stay offline by default.
- **Done when:** the C2PA project's own test files give the expected results.

### 14. Trusted time

- **Why:** a signer can set their computer's clock to any date.
- **Build:** optionally ask an outside timestamp service (RFC 3161) to sign the seal's hash. The picture itself is never sent.
- **Done when:** `verify` separates "the signer claims this time" from "an outside service confirms this time".

### 15. Encrypted sharing

```sh
batash lock photo.jpg -for alice.pub
```

- **Use:** the `age` library and format, so that people can also open files with other `age` tools. We do not design our own.
- **Watch out:** the file's size and name can still reveal something.
- **Done when:** files open with the standard `age` program, and a changed file is refused.

### Preparing for quantum computers

Large quantum computers could one day break Ed25519. A standard replacement, ML-DSA (FIPS 204), already exists. The version number in the seal format lets us add it later, probably used *together* with Ed25519. The Rust library is still young, so there is no need to rush.

---

## Stage 4: secure watermarks

Today's watermark is an experiment. Its key is a plain number, its pattern is the same in every picture, and cropping defeats it.

### 16. Survive crop and resize

- **Build:** a repeating pattern that lets the detector find its place again after the picture is moved or scaled.
- **Watch out:** trying many positions creates more chances for a false match. The threshold must be measured again with the full search included.
- **Done when:** `sweep` shows clear detection after a 10% crop and a resize to 75%, with false alarms still at the target rate.

### 17. Secret patterns

- **Build:** a 256-bit random key, with HMAC or HKDF creating a different pattern for each picture or group. Someone who collects many marked pictures should not be able to average them and reveal the pattern.
- **Watch out:** the detector has to know which pattern to look for, so this needs careful design together with step 16. Anyone who holds the detection key can also forge or attack the mark.
- **Done when:** a test that averages 1,000 marked pictures fails to recover a usable pattern.

### 18. Leak tracing

```sh
batash trace make report.png -for alice,bob,carol
batash trace find leaked.jpg
```

- **Build:** a hidden ID in each person's copy, with error correction so that damage does not turn one ID into another. Names stay in a private list, never in the picture.
- **Watch out:** several people can compare or mix their copies to hide the source. A match is a clue for an investigation, **not proof of guilt**. In many places, people must be told that copies are traceable.
- **Done when:** the chance of naming the wrong person is measured and published.

### 19. Tamper map

- **Build:** a fragile second mark that breaks where the picture is edited, shown as a highlighted map.
- **Watch out:** ordinary JPEG saving also disturbs it, so the first version should support lossless files only. It works only for pictures protected *before* the edit.
- **Done when:** a pasted patch of 32 × 32 pixels is found in the right place.

---

## Stage 5: ready for real use

### 20. Sandbox

- **Build:** decode pictures in a separate process with no network, no access to other files, and strict memory and time limits. On Linux, `landlock` can restrict files; blocking other system calls needs a second tool such as seccomp.
- **Done when:** a test process that tries to read another file or open a connection is stopped.

### 21. Safe releases

- **Build:** `cargo-audit` and `cargo-deny` in CI to catch vulnerable libraries and unsuitable licences. Signed downloads, published hashes, and a list of every included component (an SBOM).
- **Done when:** a user can check that a download really came from this project.

### 22. Outside review

- **Build:** a written description of every format and key use, then a review by independent security experts.
- **Until then:** the README must say that the cryptographic parts have not been independently reviewed.
- **Done when:** the report is public and its serious findings are fixed.

---

## How we work through this

For every step:

1. Agree on the smallest useful version.
2. Write the tests first, including attacks that must fail.
3. Build it, and measure false alarms where that applies.
4. Update the guide and tick the box here.
5. Only then start the next one.

**Words we use carefully:** say "nothing found", not "safe". Say "signed by this key", not "authentic". Say "this matches", not "this proves".
