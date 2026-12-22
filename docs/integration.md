# Using craft-fonts in a Crafting App

craft-fonts is a **fully optional** source of fonts. An app must build, test and run without it;
with it, the app embeds the fonts listed in `fonts/manifest.txt` and uses them (today: Japanese
UI and document fallback).

## Why not a Cargo dependency

Cargo resolves every dependency in `Cargo.toml`, optional ones included, even when the feature
that enables them is off. A git dependency on craft-fonts would make every build (offline, in a
fork, on a mirror) need this repository. So apps never list craft-fonts in `Cargo.toml`. The build
option is an environment variable instead.

## The build option: `CRAFT_FONTS_DIR`

```sh
git clone https://github.com/storytold/craft-fonts ../craft-fonts
CRAFT_FONTS_DIR=$PWD/../craft-fonts cargo build --release
```

- **Unset** (the default): nothing changes. The app uses its own bundled fonts and system fonts.
- **Set to a craft-fonts checkout:** the app's `build.rs` reads `fonts/manifest.txt` and embeds
  every font it lists.
- **Set to an invalid checkout** (no manifest, missing file, or a selected font fails its SHA-256 check): the build prints a `cargo::warning` and
  carries on without craft-fonts, unless `CRAFT_FONTS_REQUIRED=1` is also set, which turns it
  into a build error. Required builds also fail if the directory is unset, the manifest is empty,
  or the selection matches no fonts. Release workflows set both variables.

Use an **absolute** path (e.g. `CRAFT_FONTS_DIR=$PWD/../craft-fonts`): Cargo runs build scripts in
the crate's own directory, so a relative path would resolve from there. `CRAFT_FONTS_DIR` is read by
`build.rs`, so changing it rebuilds only the crate that embeds the fonts.

## The `build.rs` recipe

Put this in the build script of the one crate that installs fonts (usually the UI or text crate).
Copy [`parse.rs`](../crates/craft-fonts/src/parse.rs) and
[`checkout.rs`](../crates/craft-fonts/src/checkout.rs) beside the app's `build.rs`. Add these dependencies to the crate that runs the build script.
The app still resolves no Git dependency on the font checkout.

```toml
[build-dependencies]
cap-primitives = "4.0.3"
sha2 = "0.11"

[target.'cfg(unix)'.build-dependencies]
libc = "0.2"
```

Checkout validation opens regular files through a confined directory handle, without following
symlinks inside the checkout. Embedding verifies each selected font against its manifest SHA-256
before writing a bounded copy to Cargo's `OUT_DIR`. The limits are
64 KiB for the manifest, 128 entries, 64 MiB of fonts total and 64 KiB per licence. Duplicate
font files or family/style pairs are rejected.

```rust
mod parse;
#[allow(dead_code)]
mod checkout;

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_DIR");
    println!("cargo::rerun-if-env-changed=CRAFT_FONTS_REQUIRED");
    let dir = std::env::var_os("CRAFT_FONTS_DIR").map(PathBuf::from);
    let required = std::env::var_os("CRAFT_FONTS_REQUIRED").as_deref()
        == Some(std::ffi::OsStr::new("1"));
    if let Some(dir) = &dir {
        println!("cargo::rerun-if-changed={}", dir.join("fonts").display());
    }
    // Web builds embed only the UI font to stay within their size budget.
    const WEB_FONTS: &[(&str, &str)] = &[("BIZ UDPGothic", "Regular")];
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    let assets = checkout::select_checkout(dir.as_deref(), required, |entry| {
        !wasm || WEB_FONTS.contains(&(entry.family.as_str(), entry.style.as_str()))
    }).and_then(|assets| {
        let snapshots = checkout::stage_fonts(&assets, &out_dir)?;
        Ok(assets.into_iter().zip(snapshots))
    });
    let mut src = String::from("pub static CRAFT_FONTS: &[CraftFont] = &[\n");
    match assets {
        Ok(assets) => {
            for (asset, snapshot) in assets {
                let entry = &asset.entry;
                let _ = writeln!(
                    src,
                    "    CraftFont {{ family: {:?}, style: {:?}, scripts: &{:?}, bytes: include_bytes!({:?}) }},",
                    entry.family, entry.style, entry.scripts, snapshot.display().to_string(),
                );
            }
        }
        Err(e) if required => panic!("craft-fonts: {e}"),
        Err(e) => println!("cargo::warning=building without craft-fonts: {e}"),
    }
    src.push_str("];\n");
    let out = out_dir.join("craft_fonts.rs");
    if let Err(e) = std::fs::write(&out, src) {
        println!("cargo::error=writing {}: {e}", out.display());
    }
}
```

And in the crate:

```rust
/// A font from the optional craft-fonts build input (empty unless built with `CRAFT_FONTS_DIR`).
pub struct CraftFont {
    pub family: &'static str,
    pub style: &'static str,
    /// ISO 15924 scripts the font is for, e.g. `"Jpan"`.
    pub scripts: &'static [&'static str],
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/craft_fonts.rs"));
```

`CRAFT_FONTS` is always defined, so there is no `cfg` to thread through: an empty slice means the
app was built without craft-fonts. Code that uses it must work when it is empty.

## Using the fonts

- **UI (egui):** add each `Jpan` font as a fallback at the end of every font family, after the
  app's own fonts and before system-font discovery, so Japanese text renders the same everywhere
  the app was built with craft-fonts.
- **Document text engines:** register them as fallback faces for Japanese, after the document's
  requested font and the app's bundled fonts.
- **Web (wasm32):** the recipe embeds only `BIZ UDPGothic Regular` (~4.5 MB); the full catalog is
  ~40 MB, over typical per-file hosting limits. If the app's web build has a size check, measure
  with `CRAFT_FONTS_DIR` set and adjust `WEB_FONTS` if it fails. Required web builds need at least one matching font.
- Prefer `BIZ UDPGothic` for UI text and `Shippori Mincho` / `BIZ UDMincho` for serif document
  text.
- Tests that assert on these fonts' glyphs must skip (not fail) when `CRAFT_FONTS` is empty, and
  CI should run them with `CRAFT_FONTS_DIR` set so they are exercised.

## Releases and licences

The fonts are OFL-1.1: they can be embedded and redistributed, but the licence text must go with
them. In `release.yml`, check out craft-fonts at a pinned commit and build with it:

```yaml
- uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5 # v4.3.1
  with:
    repository: storytold/craft-fonts
    ref: <full commit SHA>        # bump deliberately
    path: craft-fonts
# then, on the build steps:
env:
  CRAFT_FONTS_DIR: ${{ github.workspace }}/craft-fonts
  CRAFT_FONTS_REQUIRED: "1"
```

Packages built with craft-fonts must include each embedded font's licence file (copy
`$CRAFT_FONTS_DIR/fonts/*/OFL.txt` into the package's licences, named after the family) and the
app's `NOTICE` must say that builds made with `CRAFT_FONTS_DIR` embed the fonts listed in
craft-fonts' `ATTRIBUTION.md`.

To generate a CycloneDX 1.6 inventory of a pinned checkout, run
`cargo run --locked -p craft-fonts-tests --bin font-audit -- --sbom . > fonts.cdx.json`
from that checkout. It covers every font listed in the manifest, including any fonts omitted
by the app's build selection.

## Adding a font

1. Put the file and its licence under `fonts/<family>/`, from a pinned upstream commit.
2. Add a manifest line with its SHA-256 and a raw GitHub artifact URL at a full commit SHA.
   Add an `ATTRIBUTION.md` row and record the licence path, upstream URL and SHA-256 in
   `crates/craft-fonts-tests/src/bin/licence-pins.txt`. Use the same upstream commit as the font.
3. `cargo test --workspace`: `craft-fonts-tests` checks the checksum, licence, family name and,
   for Japanese fonts, coverage and vertical-text support. Add assertions for any new script.
4. Run `cargo run --locked -p craft-fonts-tests --bin font-audit -- --upstream .`
   to compare the bundled fonts and licences with the pinned sources. CI runs the same command.
