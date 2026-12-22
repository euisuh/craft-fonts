import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from fontTools.ttLib import TTFont


ROOT = Path(__file__).resolve().parents[1]


class FontSubsetTest(unittest.TestCase):
    def test_thai_sara_am_shapes_like_the_source(self):
        source = ROOT / "fonts/noto-sans-thai/NotoSansThai.ttf"
        text = "น้ำ"

        def shape(font):
            return json.loads(subprocess.check_output([
                "hb-shape", "--output-format=json", "--no-glyph-names", str(font), text,
            ]))

        with tempfile.TemporaryDirectory() as directory:
            corpus = Path(directory) / "thai.txt"
            output = Path(directory) / "thai.woff2"
            sfnt = Path(directory) / "thai.ttf"
            corpus.write_text(text, encoding="utf-8")
            subprocess.run([
                sys.executable, str(ROOT / "tools/font-subset.py"), str(source),
                str(corpus), str(output), "--max-bytes", "32768",
            ], check=True, capture_output=True)
            with TTFont(output) as font:
                font.flavor = None
                font.save(sfnt)

            expected, actual = shape(source), shape(sfnt)
            self.assertEqual(len(actual), 4)
            self.assertTrue(all(glyph["g"] != 0 for glyph in actual), actual)
            # Subsetting renumbers glyph IDs, so compare clusters and positions.
            for run in (expected, actual):
                for glyph in run:
                    del glyph["g"]
            self.assertEqual(actual, expected)

    def test_corpus_coverage_and_budget(self):
        source = ROOT / "fonts/biz-ud-pgothic/BIZUDPGothic-Regular.ttf"
        with tempfile.TemporaryDirectory() as directory:
            corpus = Path(directory) / "corpus.txt"
            output = Path(directory) / "ui.woff2"
            command = [sys.executable, str(ROOT / "tools/font-subset.py"), str(source),
                       str(corpus), str(output), "--max-bytes"]
            # Split a multibyte character across the UTF-8 decoder's read boundary.
            corpus.write_text("A" * (64 * 1024 - 1) + "日本 \t\r\n", encoding="utf-8")

            too_large = subprocess.run([*command, "1"], capture_output=True, text=True)
            self.assertNotEqual(too_large.returncode, 0)
            self.assertIn("exceeding", too_large.stderr)
            self.assertFalse(output.exists())

            result = subprocess.run([*command, "32768"], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            with TTFont(output) as font:
                self.assertEqual(font.flavor, "woff2")
                self.assertEqual(set(font.getBestCmap()), set(map(ord, "日本 A")))
            self.assertLessEqual(output.stat().st_size, 32768)

            previous = output.read_bytes()
            existing = subprocess.run([*command, "32768"], capture_output=True, text=True)
            self.assertNotEqual(existing.returncode, 0)
            self.assertEqual(output.read_bytes(), previous)
            output.unlink()

            corpus.write_text("日本\U0010ffff", encoding="utf-8")
            missing = subprocess.run([*command, "32768"], capture_output=True, text=True)
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("U+10FFFF", missing.stderr)
            self.assertFalse(output.exists())

            corpus.write_bytes(b"A" * (64 * 1024) + b"\xff")
            invalid = subprocess.run([*command, "32768"], capture_output=True, text=True)
            self.assertNotEqual(invalid.returncode, 0)
            self.assertIn("utf-8", invalid.stderr)
            self.assertFalse(output.exists())
