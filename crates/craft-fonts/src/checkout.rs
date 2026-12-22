//! Checked checkout access shared with dependency-free downstream build scripts.

use crate::parse::{Entry, ManifestError, parse_manifest};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// Maximum combined size of the manifest's font files.
pub const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_LICENCE_BYTES: u64 = 64 * 1024;

/// Why a checkout could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// A file could not be read or failed validation.
    Io { path: PathBuf, error: io::Error },
    /// The manifest is malformed.
    Manifest(ManifestError),
    /// A required build did not specify a checkout.
    MissingDirectory,
    /// No fonts were selected.
    EmptySelection,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Manifest(e) => e.fmt(f),
            Self::MissingDirectory => f.write_str("CRAFT_FONTS_DIR is required"),
            Self::EmptySelection => f.write_str("no craft-fonts fonts selected"),
        }
    }
}

impl std::error::Error for LoadError {}

/// A manifest entry with checked asset paths.
#[derive(Debug)]
pub struct Asset {
    /// The manifest entry.
    pub entry: Entry,
    font_path: PathBuf,
    licence_path: PathBuf,
    font_size: u64,
}

impl Asset {
    /// Canonical path of the validated font file for build-time embedding.
    pub fn font_path(&self) -> &Path {
        &self.font_path
    }

    /// Read the font, bounded by the size observed during validation.
    pub fn font_bytes(&self) -> Result<Vec<u8>, LoadError> {
        read_bounded(&self.font_path, self.font_size)
    }

    /// Read the licence, bounded to 64 KiB.
    pub fn licence_bytes(&self) -> Result<Vec<u8>, LoadError> {
        read_bounded(&self.licence_path, MAX_LICENCE_BYTES)
    }
}

fn at(path: &Path, error: io::Error) -> LoadError {
    LoadError::Io {
        path: path.to_owned(),
        error,
    }
}

fn invalid(path: &Path, message: &str) -> LoadError {
    at(path, io::Error::new(io::ErrorKind::InvalidData, message))
}

fn regular_file(root: &Path, relative: &str) -> Result<(PathBuf, u64), LoadError> {
    let path = Path::new(relative);
    let tail = path
        .strip_prefix("fonts")
        .map_err(|_| invalid(path, "expected a path under fonts/"))?;
    if path.is_absolute()
        || relative.contains(['\\', ':'])
        || relative.split('/').any(|part| part == "." || part == "..")
        || !tail
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(invalid(
            path,
            "expected a checkout-relative path under fonts/ without traversal",
        ));
    }
    let joined = root.join(tail);
    let resolved = joined.canonicalize().map_err(|error| at(&joined, error))?;
    if !resolved.starts_with(root) {
        return Err(invalid(&joined, "path resolves outside fonts/"));
    }
    let metadata = resolved.metadata().map_err(|error| at(&resolved, error))?;
    if !metadata.is_file() {
        return Err(invalid(&resolved, "expected a regular file"));
    }
    Ok((resolved, metadata.len()))
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, LoadError> {
    let file = File::open(path).map_err(|error| at(path, error))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| at(path, error))?;
    if bytes.len() as u64 > limit {
        return Err(invalid(
            path,
            &format!("exceeds the {limit}-byte read limit"),
        ));
    }
    Ok(bytes)
}

/// Validate a checkout before selecting fonts. An unset optional checkout returns an empty
/// selection. A configured checkout must contain at least one matching font.
pub fn select_checkout(
    dir: Option<&Path>,
    required: bool,
    select: impl Fn(&Entry) -> bool,
) -> Result<Vec<Asset>, LoadError> {
    let Some(dir) = dir else {
        return if required {
            Err(LoadError::MissingDirectory)
        } else {
            Ok(Vec::new())
        };
    };
    let dir = dir.canonicalize().map_err(|error| at(dir, error))?;
    let fonts = dir.join("fonts");
    let root = fonts.canonicalize().map_err(|error| at(&fonts, error))?;
    if root != fonts || !root.is_dir() {
        return Err(invalid(
            &fonts,
            "expected a real fonts/ directory in the checkout",
        ));
    }

    let (manifest, _) = regular_file(&root, "fonts/manifest.txt")?;
    let text = String::from_utf8(read_bounded(
        &manifest,
        crate::parse::MAX_MANIFEST_BYTES as u64,
    )?)
    .map_err(|error| at(&manifest, io::Error::new(io::ErrorKind::InvalidData, error)))?;
    let entries = parse_manifest(&text).map_err(LoadError::Manifest)?;
    let mut paths = HashSet::new();
    let mut remaining = MAX_FONT_BYTES;
    let mut selected = Vec::new();
    for entry in entries {
        let (font_path, font_size) = regular_file(&root, &entry.file)?;
        if !paths.insert(font_path.clone()) {
            return Err(invalid(&font_path, "duplicate font file"));
        }
        remaining = remaining
            .checked_sub(font_size)
            .ok_or_else(|| invalid(&font_path, "manifest fonts exceed 64 MiB in total"))?;
        let (licence_path, licence_size) = regular_file(&root, &entry.licence_file)?;
        if licence_size > MAX_LICENCE_BYTES {
            return Err(invalid(&licence_path, "licence exceeds 64 KiB"));
        }
        if select(&entry) {
            selected.push(Asset {
                entry,
                font_path,
                licence_path,
                font_size,
            });
        }
    }
    if selected.is_empty() {
        return Err(LoadError::EmptySelection);
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Checkout(PathBuf);

    impl Checkout {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "craft-fonts-checkout-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            fs::create_dir(dir.join("fonts")).unwrap();
            fs::write(dir.join("fonts/font.ttf"), b"font").unwrap();
            fs::write(dir.join("fonts/OFL.txt"), b"licence").unwrap();
            Self(dir)
        }

        fn manifest(&self, text: &str) {
            fs::write(self.0.join("fonts/manifest.txt"), text).unwrap();
        }

        fn all(&self) -> Result<Vec<Asset>, LoadError> {
            select_checkout(Some(&self.0), true, |_| true)
        }
    }

    impl Drop for Checkout {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entry(family: &str, file: &str, licence: &str) -> String {
        format!(
            "{family} | Regular | {file} | Jpan | OFL-1.1 | {licence} | {} | source\n",
            "0".repeat(64)
        )
    }

    #[test]
    fn required_checkout_must_select_fonts() {
        assert!(matches!(
            select_checkout(None, true, |_| true),
            Err(LoadError::MissingDirectory)
        ));
        assert!(select_checkout(None, false, |_| true).unwrap().is_empty());
        let checkout = Checkout::new();
        let missing = checkout.0.join("missing");
        assert!(matches!(
            select_checkout(Some(&missing), true, |_| true),
            Err(LoadError::Io { .. })
        ));
        checkout.manifest("# empty\n");
        assert!(matches!(checkout.all(), Err(LoadError::EmptySelection)));
        checkout.manifest(&entry("Other", "fonts/font.ttf", "fonts/OFL.txt"));
        assert_eq!(checkout.all().unwrap()[0].font_bytes().unwrap(), b"font");
        assert!(matches!(
            select_checkout(Some(&checkout.0), true, |e| e.family == "BIZ UDPGothic"),
            Err(LoadError::EmptySelection)
        ));
    }

    #[test]
    fn paths_must_be_relative_regular_files_under_fonts() {
        let checkout = Checkout::new();
        let absolute = checkout.0.join("fonts/font.ttf");
        for file in [
            absolute.to_str().unwrap(),
            "fonts/../outside.ttf",
            "fonts/dir",
            "C:\\font.ttf",
        ] {
            fs::create_dir_all(checkout.0.join("fonts/dir")).unwrap();
            checkout.manifest(&entry("A", file, "fonts/OFL.txt"));
            assert!(
                matches!(checkout.all(), Err(LoadError::Io { .. })),
                "{file}"
            );
        }
        checkout.manifest(&entry("A", "fonts/font.ttf", "fonts/../OFL.txt"));
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_cannot_escape_or_alias_a_listed_font() {
        use std::os::unix::fs::symlink;
        let checkout = Checkout::new();
        fs::write(checkout.0.join("outside"), b"outside").unwrap();
        symlink("../outside", checkout.0.join("fonts/escape")).unwrap();
        symlink("font.ttf", checkout.0.join("fonts/alias")).unwrap();
        checkout.manifest(&entry("A", "fonts/escape", "fonts/OFL.txt"));
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
        checkout.manifest(&entry("A", "fonts/font.ttf", "fonts/escape"));
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
        let a = entry("A", "fonts/font.ttf", "fonts/OFL.txt");
        let b = entry("B", "fonts/alias", "fonts/OFL.txt");
        checkout.manifest(&(a + &b));
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));

        let manifest = checkout.0.join("fonts/manifest.txt");
        fs::remove_file(&manifest).unwrap();
        symlink("../outside", &manifest).unwrap();
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
        fs::rename(checkout.0.join("fonts"), checkout.0.join("elsewhere")).unwrap();
        symlink("elsewhere", checkout.0.join("fonts")).unwrap();
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
    }

    #[test]
    fn rejects_duplicates_and_checks_read_budgets() {
        let checkout = Checkout::new();
        let line = entry("A", "fonts/font.ttf", "fonts/OFL.txt");
        checkout.manifest(&line.repeat(2));
        assert!(matches!(
            checkout.all(),
            Err(LoadError::Manifest(ManifestError::Duplicate { .. }))
        ));

        let max = crate::parse::MAX_MANIFEST_BYTES;
        checkout.manifest(&"#".repeat(max + 1));
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
        assert_eq!(
            parse_manifest(&"#".repeat(max + 1)),
            Err(ManifestError::TooLarge)
        );
        let many: String = (0..129)
            .map(|n| {
                entry(
                    &format!("Family {n}"),
                    &format!("fonts/{n}.ttf"),
                    "fonts/OFL.txt",
                )
            })
            .collect();
        assert_eq!(parse_manifest(&many), Err(ManifestError::TooManyEntries));

        checkout.manifest(&line);
        let assets = checkout.all().unwrap();
        fs::write(checkout.0.join("fonts/font.ttf"), b"larger").unwrap();
        assert!(assets[0].font_bytes().is_err());

        let second = entry("B", "fonts/second.ttf", "fonts/OFL.txt");
        checkout.manifest(&(line + &second));
        File::create(checkout.0.join("fonts/font.ttf"))
            .unwrap()
            .set_len(MAX_FONT_BYTES)
            .unwrap();
        fs::write(checkout.0.join("fonts/second.ttf"), b"extra").unwrap();
        assert!(matches!(checkout.all(), Err(LoadError::Io { .. })));
    }
}
