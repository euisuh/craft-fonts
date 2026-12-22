#!/usr/bin/env python3
"""Compare font shaping and rendering in two checkouts using HarfBuzz."""

import argparse
import base64
from html import escape
import json
from pathlib import Path
import subprocess

SAMPLES = {
    "Arab": ("ar", "rtl", "السَّلَامُ عَلَيْكُمْ"),
    "Hans": ("zh-cn", "ltr", "打开文件，保存设置。"),
    "Jpan": ("ja", "ltr", "日本語の文書「こんにちは」"),
    "Latn": ("en", "ltr", "AV office 0123"),
    "Thai": ("th", "ltr", "น้ำขึ้น"),
}


def specimens(root):
    fonts = {}
    for line in (root / "fonts/manifest.txt").read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        family, style, file, scripts, *_ = map(str.strip, line.split("|"))
        path = (root / file).resolve(strict=True)
        if not path.is_relative_to(root / "fonts") or not path.is_file():
            raise ValueError(f"invalid font path: {file}")
        for script in scripts.split(","):
            if script in SAMPLES:
                key = (family, style, script)
                if key in fonts:
                    raise ValueError(f"duplicate specimen: {key}")
                fonts[key] = path
    return fonts


def inspect(path, script):
    language, direction, sample = SAMPLES[script]
    args = [f"--language={language}", f"--direction={direction}", str(path), sample]
    try:
        run = json.loads(subprocess.check_output([
            "hb-shape", "--font-size=1000", "--output-format=json", "--no-glyph-names", *args,
        ]))
        image = subprocess.check_output([
            "hb-view", "--font-size=40", "--output-format=png", *args,
        ])
    except subprocess.CalledProcessError as error:
        raise ValueError(f"HarfBuzz failed for {path} ({script})") from error
    if not run or not image.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError(f"HarfBuzz returned an empty run or invalid PNG for {path} ({script})")
    return run, image


def specimen_cell(result, sample):
    if result is None:
        return "<td>Absent</td>"
    run, image = result
    missing = sum(glyph["g"] == 0 for glyph in run)
    png = base64.b64encode(image).decode("ascii")
    return (
        f'<td><img src="data:image/png;base64,{png}" alt="{escape(sample)}">'
        f"<p>Missing glyphs: {missing}</p>"
        f"<details><summary>Glyph IDs, clusters, offsets and advances</summary>"
        f"<pre>{escape(json.dumps(run, indent=2))}</pre></details></td>"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("output", type=Path, help="new HTML report")
    args = parser.parse_args()
    try:
        baseline, candidate = (specimens(path.resolve()) for path in (args.baseline, args.candidate))
        if not (baseline or candidate):
            raise ValueError("no fonts with supported script samples")
        rows = []
        for key in sorted(baseline.keys() | candidate.keys()):
            family, style, script = key
            before = inspect(baseline[key], script) if key in baseline else None
            after = inspect(candidate[key], script) if key in candidate else None
            if before is None:
                status = "Added"
            elif after is None:
                status = "Removed"
            else:
                shaping = "same" if before[0] == after[0] else "changed"
                rendering = "same" if before[1] == after[1] else "changed"
                status = f"Shaping {shaping}<br>Rendering {rendering}"
            language, direction, sample = SAMPLES[script]
            rows.append(
                f'<tr><th scope="row">{escape(f"{family} {style} · {script}")}'
                f'<p lang="{language}" dir="{direction}">{sample}</p></th>'
                f'<td>{status}</td>{specimen_cell(before, sample)}{specimen_cell(after, sample)}</tr>'
            )
        with args.output.open("x", encoding="utf-8") as report:
            report.write("""<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Font regression report</title>
<style>
body { font: 1rem/1.5 system-ui, sans-serif; margin: 1.5rem auto; padding: 0 1rem; max-width: 75rem; }
div { overflow-x: auto; }
table { border-collapse: collapse; width: 100%; }
th, td { border-bottom: 1px solid #a6b3c3; padding: .75rem; text-align: start; vertical-align: top; }
thead { background: #e8f0fa; }
img { max-width: 100%; height: auto; }
th p { width: fit-content; font-weight: normal; }
summary { cursor: pointer; }
</style>
<h1>Font regression report</h1>
<p>Shaping compares glyph IDs, clusters and positions at 1000 units per em.
Glyph renumbering can change the shaping result while rendering stays the same.</p>
<div role="region" aria-label="Font comparisons" tabindex="0"><table>
<thead><tr><th scope="col">Specimen</th><th scope="col">Comparison</th>
<th scope="col">Baseline</th><th scope="col">Candidate</th></tr></thead><tbody>
""")
            report.write("\n".join(rows))
            report.write("\n</tbody></table></div></html>\n")
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
