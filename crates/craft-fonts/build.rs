//! Turns `fonts/manifest.txt` into a static table (and, with the `embed` feature, the font bytes).

#[path = "src/checkout.rs"]
#[allow(dead_code)]
mod checkout;
#[path = "src/parse.rs"]
mod parse;

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let root = manifest_dir.join("../..");
    println!("cargo::rerun-if-changed={}", root.join("fonts").display());
    let assets = checkout::select_checkout(Some(&root), true, |_| true)
        .unwrap_or_else(|e| fail(&e.to_string()));
    let embed = std::env::var_os("CARGO_FEATURE_EMBED").is_some();

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    let mut src = String::from(
        "/// Every font in `fonts/manifest.txt`, in manifest order.\npub static FONTS: &[Font] = &[\n",
    );
    for asset in &assets {
        let e = &asset.entry;
        let scripts: Vec<String> = e.scripts.iter().map(|s| format!("{s:?}")).collect();
        let _ = writeln!(
            src,
            "    Font {{ family: {:?}, style: {:?}, file: {:?}, scripts: &[{}], licence: {:?}, licence_file: {:?}, sha256: {:?}, source: {:?} }},",
            e.family,
            e.style,
            e.file,
            scripts.join(", "),
            e.licence,
            e.licence_file,
            e.sha256,
            e.source
        );
    }
    src.push_str("];\n");
    if embed {
        src.push_str("/// The bytes of each font in [`FONTS`], same order.\nstatic EMBEDDED: &[&[u8]] = &[\n");
        let snapshots =
            checkout::stage_fonts(&assets, &out_dir).unwrap_or_else(|e| fail(&e.to_string()));
        for path in snapshots {
            let _ = writeln!(src, "    include_bytes!({:?}),", path.display().to_string());
        }
        src.push_str("];\n");
    }
    let out = out_dir.join("manifest.rs");
    if let Err(e) = std::fs::write(&out, src) {
        fail(&format!("writing {}: {e}", out.display()));
    }
}

/// Build scripts report errors by failing; this keeps the message readable.
#[allow(clippy::panic)]
fn fail(msg: &str) -> ! {
    panic!("craft-fonts: {msg}")
}
