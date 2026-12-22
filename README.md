craft-fonts
===========

Reusable fonts for the Crafting Apps.

This library is meant to have the following:

1. Reusable font assets. These may be large files, and since we're using a separate repo for storing them,
   We're not afraid of potentially having to do a git reset to purge stale assets. It won't impact the other
   repos with core app and library functionality.

2. Additional cross-cutting Rust libraries for dealing with fonts. It's uncertain whether it's better to
   have code packages as individual repos as one classically does, or whether we should take a
   more "biology-inspired" approach of copying innovations between repos as a form of lateral code/information
   exchange.

## What's here

| Path | What |
|---|---|
| `fonts/` | The font files, one directory per family, each with its licence. |
| `fonts/manifest.txt` | Machine-readable list of every font: family, style, file, scripts, licence, SHA-256, pinned source. |
| `ATTRIBUTION.md` | Authors, pinned sources and licences. |
| `crates/craft-fonts` | Rust: the manifest as a static table, finding a checkout (`CRAFT_FONTS_DIR`), loading it, and an `embed` feature that compiles the fonts in. |
| `crates/craft-fonts-tests` | Tests asserted on these fonts: checksums, licences, family names, Japanese coverage and outlines, vertical-text (`vert`/`vrt2`) support. |
| `docs/integration.md` | How an app uses craft-fonts as a fully optional build input. |

### Fonts

| Family | Styles | For | Licence |
|---|---|---|---|
| BIZ UDPGothic | Regular, Bold | Japanese UI text (sans) | OFL-1.1 |
| Shippori Mincho | Regular | Japanese document text (serif) | OFL-1.1 |
| BIZ UDMincho | Regular | Japanese document text (serif) | OFL-1.1 |
| Noto Sans CJK SC | Regular | Simplified Chinese UI and document text (sans) | OFL-1.1 |
| Noto Sans Arabic | Regular (variable: wdth, wght) | Arabic UI and document text (sans) | OFL-1.1 |
| Noto Sans Thai | Regular (variable: wdth, wght) | Thai UI and document text (sans) | OFL-1.1 |

## How the apps use it

**Fully optional, never required.** The apps don't list craft-fonts in `Cargo.toml` (Cargo would
fetch it for every build). Building with `CRAFT_FONTS_DIR=<path to this checkout>` makes an app
embed the fonts in `fonts/manifest.txt`; without it, the app builds and runs as before. Release
builds check out a pinned commit of this repo and set the option. See
[`docs/integration.md`](docs/integration.md).

**Font assets for the Crafting Apps belong here**, not in the app repos: add the file, its licence,
a manifest line and an attribution row, and the tests check it.

## Develop

```sh
cargo test --workspace                       # all font assertions
cargo test -p craft-fonts --features embed   # the embedded bytes match the files
```

## Audit a checkout

```sh
cargo run --locked -p craft-fonts-tests --bin font-audit -- .
cargo run --locked -p craft-fonts-tests --bin font-audit -- --upstream .
cargo run --locked -p craft-fonts-tests --bin font-audit -- --sbom . > fonts.cdx.json
```

Pass the path to any craft-fonts checkout. The audit prints each font's licence, licence file,
and pinned artifact URL. It checks SHA-256 values for each font and its complete upstream licence.
Each approved artifact URL has its own entry in the audit's
[`licence-pins.txt`](crates/craft-fonts-tests/src/bin/licence-pins.txt), including styles that
share a licence. Workspace tests check that every bundled font appears in the manifest.
The optional upstream check uses `curl` to compare both files byte for byte with their pinned
sources. CI runs the upstream command.

`--sbom` checks the local files and emits a reproducible CycloneDX 1.6 JSON inventory of
the checkout's bundled fonts. Each component records the font SHA-256, SPDX licence ID,
licence path and SHA-256, and pinned upstream URLs for both files. It runs offline and
emits a document only after all assets pass verification.

## Subset a font for the web

Install the hash-locked FontTools and Brotli wheels in a CPython 3.12+ virtual environment. Give the CLI a source font,
a UTF-8 corpus, a new output path and a download budget in bytes.

```sh
python -m pip install -r tools/requirements-font-subset.txt
python tools/font-subset.py fonts/biz-ud-pgothic/BIZUDPGothic-Regular.ttf \
    ui-corpus.txt ui.woff2 --max-bytes 131072
```

The CLI requires cmap coverage for every distinct corpus codepoint except tabs and line breaks.
For Thai SARA AM (U+0E33), it also retains the two codepoints required by
[HarfBuzz's Thai shaper](https://github.com/harfbuzz/harfbuzz/blob/main/src/hb-ot-shaper-thai.cc#L260-L273).
It retains OpenType layout features for the subset and writes the WOFF2 only if it fits the
budget. Include all text variants needed by the site and keep the source font's licence with
the subset. Check any Reserved Font Names before publishing a modified font.

## Compare font versions

Generate a standalone HTML report with side-by-side HarfBuzz renders, missing-glyph counts
and glyph positions for Arabic, Japanese, Latin, Simplified Chinese and Thai samples.
See [the visual comparison guide](docs/font-comparison.md) for setup and examples.

Code is MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`); each font keeps its own licence.
