# Compare font versions

Install the HarfBuzz CLI tools (`hb-shape` and `hb-view`). On macOS, use
`brew install harfbuzz`. On Debian or Ubuntu, install `libharfbuzz-bin`.

From the candidate checkout, pass a baseline checkout and a new report path.

```sh
python3 tools/font-compare.py ../craft-fonts-baseline . /tmp/font-comparison.html
```

Open the report in a browser. Each row pairs the same family, style and script
from the two manifests. A row shows Added or Removed when one checkout lacks it.
Open the glyph details to compare clusters, offsets and advances in units
normalized to 1000 per em. Glyph IDs can change when fonts renumber glyphs.
Check the PNG previews alongside the shaping data to see whether such a change
affects rendering. Missing-glyph counts include each occurrence of glyph ID 0.

The single HTML file contains the PNG previews and works offline. Both sides use
the same local HarfBuzz installation, sample text and font settings. The report
covers fixed samples at default variation settings.

Run the dashboard and subsetting tests in the Python environment described in
the README, with both HarfBuzz commands on PATH.

```sh
python -m unittest discover -s tools
```
