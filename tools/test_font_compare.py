import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class FontCompareTest(unittest.TestCase):
    def test_report_compares_shaping_and_rendering_across_checkouts(self):
        paths = (ROOT / "fonts/manifest.txt").read_text(encoding="utf-8").splitlines()
        thai, = [line for line in paths if line.startswith("Noto Sans Thai |")]
        arabic, = [line for line in paths if line.startswith("Noto Sans Arabic |")]
        gothic, = [line for line in paths if line.startswith("BIZ UDPGothic | Regular |")]

        with tempfile.TemporaryDirectory() as directory:
            candidate = Path(directory)
            (candidate / "fonts").mkdir()
            (candidate / "fonts/manifest.txt").write_text(
                f"{thai}\n{arabic}\n{gothic.replace('BIZ UDPGothic', 'New Japanese family', 1)}\n",
                encoding="utf-8",
            )
            for line, source_line in ((thai, gothic), (arabic, arabic), (gothic, gothic)):
                destination = candidate / line.split(" | ")[2]
                destination.parent.mkdir(exist_ok=True)
                shutil.copyfile(ROOT / source_line.split(" | ")[2], destination)
            output = candidate / "report.html"
            command = [
                sys.executable, str(ROOT / "tools/font-compare.py"),
                str(ROOT), str(candidate), str(output),
            ]
            result = subprocess.run(command, check=False, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = output.read_text(encoding="utf-8")
            self.assertIn("Shaping same<br>Rendering same", report)
            self.assertIn("Shaping changed<br>Rendering changed", report)
            self.assertIn("<td>Added</td>", report)
            self.assertIn("<td>Removed</td>", report)
            thai_row, = [row for row in report.split("</tr>") if "Regular · Thai" in row]
            self.assertRegex(thai_row, r"Missing glyphs: [1-9][0-9]*")
            self.assertIn('lang="ar" dir="rtl"', report)
            self.assertIn("data:image/png;base64,iVBOR", report)

            result = subprocess.run(command, check=False, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(output.read_text(encoding="utf-8"), report)
