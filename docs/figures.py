"""Draws the figures in docs/images. Needs only the Python standard library.

    batash sweep KODAK_DIR --out runs.jsonl
    batash calibrate KODAK_DIR --json > calibration.json
    batash pareto runs.jsonl --json > pareto.json
    python3 docs/figures.py runs.jsonl calibration.json pareto.json
"""

import json
import sys
from html import escape
from pathlib import Path

OUT = Path(__file__).parent / "images"
INK, MUTED, LINE, PALE = "#191919", "#5c5c5c", "#c9c9c9", "#f3f4f6"
BLUE, ORANGE, GREY = "#257de0", "#f47230", "#b4b4b4"


class Figure:
    def __init__(self, name, width, height, summary):
        self.file = OUT / f"{name}.svg"
        self.parts = [
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
            f'width="{width}" height="{height}" role="img" aria-label="{escape(summary)}" '
            'font-family="system-ui, -apple-system, Segoe UI, Roboto, Helvetica, Arial, sans-serif">',
            f"<title>{escape(summary)}</title>",
            '<defs><marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" '
            f'markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="{MUTED}"/>'
            "</marker></defs>",
            f'<rect width="{width}" height="{height}" rx="8" fill="#ffffff"/>',
        ]

    def text(self, x, y, value, size=13, colour=INK, anchor="start", bold=False):
        weight = ' font-weight="600"' if bold else ""
        self.parts.append(
            f'<text x="{x}" y="{y}" font-size="{size}" fill="{colour}" text-anchor="{anchor}"{weight}>'
            f"{escape(str(value))}</text>"
        )

    def rect(self, x, y, w, h, fill="#ffffff", stroke="none", rx=0, dash=False, hint=None):
        extra = ' stroke-dasharray="4 4"' if dash else ""
        body = f"<title>{escape(hint)}</title>" if hint else ""
        self.parts.append(
            f'<rect x="{x:g}" y="{y:g}" width="{w:g}" height="{h:g}" rx="{rx}" fill="{fill}" '
            f'stroke="{stroke}"{extra}>{body}</rect>'
        )

    def box(self, x, y, w, h, title, *lines, fill=PALE, stroke=LINE, dash=False):
        self.rect(x, y, w, h, fill, stroke, 8, dash)
        top = y + h / 2 - 9 * len(lines) + 5
        self.text(x + w / 2, top, title, 15, anchor="middle", bold=True)
        for i, line in enumerate(lines):
            self.text(x + w / 2, top + 19 + 17 * i, line, 13, MUTED, "middle")

    def path(self, d, arrow=True, colour=MUTED, dash=False, width=1.5):
        extra = ' marker-end="url(#arrow)"' if arrow else ""
        extra += ' stroke-dasharray="4 4"' if dash else ""
        self.parts.append(
            f'<path d="{d}" fill="none" stroke="{colour}" stroke-width="{width}"{extra}/>'
        )

    def dot(self, x, y, colour, hint):
        self.parts.append(
            f'<circle cx="{x:.1f}" cy="{y:.1f}" r="5" fill="{colour}" fill-opacity="0.75" '
            f'stroke="#ffffff"><title>{escape(hint)}</title></circle>'
        )

    def save(self):
        self.file.write_text("\n".join([*self.parts, "</svg>"]) + "\n")


def pipeline():
    f = Figure("pipeline", 900, 400, "The steps of a sweep, from your photo to the results file")
    f.box(20, 40, 170, 84, "Your photo", "never modified", fill="#ffffff")
    f.box(250, 40, 170, 84, "1. Strip", "remove metadata,", "then verify")
    f.box(480, 40, 170, 84, "2. Mark", "add the test", "watermark")
    f.box(710, 40, 170, 84, "Marked copy", "the starting point", fill="#ffffff")
    for x in (190, 420, 650):
        f.path(f"M{x} 82H{x + 58}")
    f.path("M795 124V168H105V208")
    f.text(450, 160, "used for every step below", 13, MUTED, "middle")
    f.box(20, 210, 170, 84, "3. Change", "noise, blur, JPEG,", "resize, crop …")
    f.box(250, 210, 170, 84, "4. Measure", "how much quality", "was lost?")
    f.box(480, 210, 170, 84, "5. Detect", "is the watermark", "still there?")
    f.box(710, 210, 170, 84, "6. Record", "one line in the", "results file")
    for x in (190, 420, 650):
        f.path(f"M{x} 252H{x + 58}")
    f.path("M740 294V350H105V296")
    f.text(420, 342, "within the quality limits: try the next stronger step", 13, INK, "middle")
    f.path("M840 294V350", colour=ORANGE, width=2)
    f.text(880, 374, "limit broken: stop this ladder", 13, INK, "end")
    f.save()


def crates():
    f = Figure("crates", 900, 330, "The four crates and which ones use which")
    f.box(300, 20, 300, 80, "lab-cli", "the batash command: files,", "settings, threads, reports", fill="#e4effc", stroke=BLUE)
    f.box(20, 200, 260, 100, "transforms", "find and strip metadata;", "noise, blur, resize, crop,", "JPEG and WebP")
    f.box(320, 200, 260, 100, "watermark", "embed the open test mark", "and score an image for it")
    f.box(620, 200, 260, 100, "metrics", "PSNR, SSIM, MS-SSIM,", "frequency profile, SHA-256")
    f.path("M370 100L150 198")
    f.path("M450 100V198")
    f.path("M530 100L750 198")
    f.path("M580 250H618")
    f.text(600, 320, "reads brightness through metrics", 13, MUTED, "middle")
    f.save()


def mix(value):
    mask = (1 << 64) - 1
    z = (value + 0x9E3779B97F4A7C15) & mask
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & mask
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & mask
    return z ^ (z >> 31)


def watermark():
    f = Figure("watermark", 900, 370, "How a key becomes plus and minus nudges in each block, and then a score")
    f.text(130, 34, "1. Cut into 8×8 blocks", 15, anchor="middle", bold=True)
    for i in range(64):
        x, y = i % 8, i // 8
        shade = 120 + 10 * x + 6 * y
        f.rect(30 + 25 * x, 60 + 25 * y, 25, 25, f"rgb({shade},{shade},{shade})", "#ffffff")
    f.text(130, 290, "one block of brightness", 13, MUTED, "middle")
    f.path("M240 160H318")
    f.text(279, 148, "DCT", 13, MUTED, "middle")

    f.text(430, 34, "2. Nudge 15 wave patterns", 15, anchor="middle", bold=True)
    bits = mix(mix(mix(42)))  # the real signs for key 42 in the top-left block
    chosen = [(u, total - u) for total in (3, 4, 5) for u in range(total + 1)]
    for v in range(8):
        for u in range(8):
            fill, sign = PALE, ""
            if (u, v) in chosen:
                plus = bits >> chosen.index((u, v)) & 1
                fill, sign = (BLUE, "+") if plus else (ORANGE, "−")
            f.rect(330 + 25 * u, 60 + 25 * v, 25, 25, fill, "#ffffff")
            f.text(342.5 + 25 * u, 78 + 25 * v, sign, 16, INK if fill == ORANGE else "#ffffff", "middle", True)
    f.text(430, 290, "smooth top left, fine detail bottom right", 13, MUTED, "middle")
    f.text(430, 310, "the key picks every + and −", 13, MUTED, "middle")
    f.path("M540 160H618")
    f.text(579, 148, "all blocks", 13, MUTED, "middle")

    f.text(755, 34, "3. Compare with the key", 15, anchor="middle", bold=True)
    f.box(630, 60, 250, 90, "Right key", "the signs agree everywhere,", "so small nudges add up", fill="#e4effc", stroke=BLUE)
    f.box(630, 170, 250, 90, "Wrong key, or no mark", "agreement is pure chance,", "so it cancels out near 0")
    f.text(755, 290, "score above 5 = detected", 13, MUTED, "middle")
    f.text(450, 350, "Signs shown are the real ones for key 42 in the top-left block.", 13, MUTED, "middle")
    f.save()


def ladder(rows):
    wanted = [r for r in rows if r["transform"] == "jpeg"]
    photo = next(r["image_id"] for r in wanted if r["params"] == "jpeg:60" and r["status"] == "censored")
    steps = {r["params"]: r for r in wanted if r["image_id"] == photo}
    names = [f"jpeg:{q}" for q in (95, 90, 80, 75, 60, 50, 40, 30)]
    f = Figure("ladder", 900, 220, f"The JPEG ladder for {photo} stops at the first step that breaks a limit")
    f.text(20, 32, f"JPEG ladder for {photo}, a real example", 15, bold=True)
    for i, name in enumerate(names):
        x, row = 20 + 109 * i, steps.get(name)
        if row is None:
            f.box(x, 56, 97, 112, name, "not tried", fill="#ffffff", dash=True)
        else:
            stopped = row["status"] == "censored"
            f.box(
                x, 56, 97, 112, name, f"SSIM {row['ssim']:.3f}", f"{row['psnr']:.1f} dB",
                f"score {row['baseline_score_after']:.0f}",
                fill="#fdeade" if stopped else "#e4effc", stroke=ORANGE if stopped else BLUE,
            )
            if stopped:
                f.text(x + 48, 192, "limit broken: stop", 13, INK, "middle")
    f.text(20, 192, "Limits: SSIM at least 0.92 and PSNR at least 30 dB", 13, MUTED)
    f.save()


def survival(rows):
    photos = len({r["input_sha256"] for r in rows})
    kinds = {}
    for r in rows:
        kinds.setdefault(r["transform"], {}).setdefault(r["params"], []).append(r["status"])
    titles = {
        "rgb-jitter": "Colour noise (± steps)", "alpha-noise": "Transparent noise (opacity)",
        "blur": "Blur (sigma, pixels)", "jpeg": "JPEG (quality)", "webp": "WebP (quality)",
        "resize": "Resize (scale)", "crop": "Crop (share removed)",
    }
    columns = [["jpeg", "webp", "resize"], ["rgb-jitter", "alpha-noise", "blur", "crop"]]
    f = Figure("survival", 900, 670, "Watermark detection after each change, on 24 Kodak photos")
    f.text(20, 34, f"Is the watermark still found? Results for {photos} photos", 17, bold=True)
    x = 20
    for colour, label in [(BLUE, "found"), (ORANGE, "not found"), (GREY, "quality limit broken")]:
        f.rect(x, 52, 13, 13, colour, rx=3)
        f.text(x + 20, 63, label)
        x += 46 + 7 * len(label)
    f.text(x, 63, "blank = not tried, because an earlier step broke the limit", 13, MUTED)
    for left, names in zip((20, 470), columns):
        y = 104
        for name in names:
            f.text(left, y, titles[name], 14, bold=True)
            y += 12
            for params, statuses in kinds[name].items():
                f.text(left + 44, y + 13, params.split(":")[1], 13, MUTED, "end")
                at = left + 54
                for status, colour in [("detected", BLUE), ("not_detected", ORANGE), ("censored", GREY)]:
                    n = statuses.count(status)
                    if n:
                        w = 330 * n / photos
                        f.rect(at, y + 1, w - 2, 15, colour, rx=3, hint=f"{params}: {n} {status.replace('_', ' ')}")
                        if n >= 2:
                            f.text(at + w / 2 - 1, y + 13, n, 12, "#ffffff" if colour == BLUE else INK, "middle")
                        at += w
                y += 21
            y += 26
    f.save()


def scores(calibration):
    f = Figure("scores", 900, 230, "Detector scores of the same photos with and without the watermark")
    f.text(20, 34, "Scores with and without the watermark, 24 photos", 17, bold=True)
    at = lambda v: 150 + (v + 10) * 720 / 170
    for v in range(0, 161, 20):
        f.path(f"M{at(v):.1f} 60V180", arrow=False, colour="#e6e6e6", width=1)
        f.text(f"{at(v):.1f}", 200, v, 13, MUTED, "middle")
    f.text(510, 221, "detector score", 13, MUTED, "middle")
    f.path(f"M{at(5):.1f} 54V180", arrow=False, colour=INK, dash=True)
    f.text(f"{at(5) + 8:.1f}", 66, "threshold 5", 13)
    for y, name, field, colour in [(95, "Unmarked", "clean_score", GREY), (150, "Marked", "marked_score", BLUE)]:
        f.text(20, y + 5, name, 14, bold=True)
        for image in calibration["images"]:
            score = image[field]
            f.dot(at(score), y, colour, f"{Path(image['path']).name}: {score:.1f}")
    f.save()


def tradeoff(report):
    f = Figure("tradeoff", 900, 470, "Median quality against median watermark score for noise, blur and compression")
    steps = [s for s in report["steps"] if s["ranked"] and s["quality_reference"] == "direct"]
    f.text(20, 34, "Which changes weaken the watermark for the least quality lost?", 17, bold=True)
    f.dot(27, 59, BLUE, "best trade-off")
    f.text(40, 63, "best trade-off")
    f.dot(157, 59, GREY, "another change does better on both")
    f.text(170, 63, "another change does better on both")
    px = lambda ssim: 90 + (ssim - 0.94) * 750 / 0.06
    py = lambda score: 410 - score * 310 / 100
    for v in range(0, 101, 20):
        f.path(f"M90 {py(v):.1f}H840", arrow=False, colour="#e6e6e6", width=1)
        f.text(80, f"{py(v) + 4:.1f}", v, 13, MUTED, "end")
    for v in (0.94, 0.95, 0.96, 0.97, 0.98, 0.99, 1.0):
        f.text(f"{px(v):.1f}", 430, f"{v:.2f}", 13, MUTED, "middle")
    f.text(465, 454, "picture quality: median SSIM (better to the right)", 13, MUTED, "middle")
    f.text(90, 92, "median watermark score (weaker mark lower down)", 13, MUTED)
    f.path(f"M90 {py(5):.1f}H840", arrow=False, colour=INK, dash=True)
    f.text(96, f"{py(5) - 7:.1f}", "threshold 5: below this the mark is no longer found", 13)
    front = sorted((s for s in steps if s["on_frontier"]), key=lambda s: s["median_ssim"])
    line = "L".join(f"{px(s['median_ssim']):.1f} {py(s['median_score']):.1f}" for s in front)
    f.path("M" + line, arrow=False, colour=BLUE)
    labels = {"webp:80", "webp:90", "webp:95", "jpeg:75", "jpeg:80", "jpeg:90", "alpha-noise:0.05", "blur:0.5"}
    for s in steps:
        x, y = px(s["median_ssim"]), py(s["median_score"])
        f.dot(x, y, BLUE if s["on_frontier"] else GREY, f"{s['params']}: SSIM {s['median_ssim']:.4f}, score {s['median_score']:.1f}")
        if s["params"] in labels:
            below = s["on_frontier"]
            f.text(f"{x + (9 if below else 0):.1f}", f"{y + (16 if below else -10):.1f}", s["params"], 13, anchor="start" if below else "middle")
    f.save()


if __name__ == "__main__":
    runs = [json.loads(line) for line in open(sys.argv[1])]
    OUT.mkdir(exist_ok=True)
    pipeline()
    crates()
    watermark()
    ladder(runs)
    survival(runs)
    scores(json.load(open(sys.argv[2])))
    tradeoff(json.load(open(sys.argv[3])))
