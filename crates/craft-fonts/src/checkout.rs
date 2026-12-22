//! Checked checkout access shared with downstream build scripts.

use crate::parse::{Entry, ManifestError, parse_manifest};
use cap_primitives::ambient_authority;
use cap_primitives::fs::{FollowSymlinks, OpenOptions, open, open_ambient_dir, open_dir_nofollow};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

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

/// A manifest entry with confined handles to its checked files.
#[derive(Debug)]
pub struct Asset {
    /// The manifest entry.
    pub entry: Entry,
    font: CheckedFile,
    licence: CheckedFile,
}

impl Asset {
    /// Read the opened font within its size bound and verify its manifest SHA-256.
    pub fn font_bytes(&self) -> Result<Vec<u8>, LoadError> {
        let bytes = self.font.read(self.font.size)?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if digest != self.entry.sha256 {
            return Err(invalid(&self.font.path, "SHA-256 mismatch"));
        }
        Ok(bytes)
    }

    /// Read the opened licence, bounded to 64 KiB.
    pub fn licence_bytes(&self) -> Result<Vec<u8>, LoadError> {
        self.licence.read(MAX_LICENCE_BYTES)
    }
}

/// Write bounded font snapshots to the build's OUT_DIR for inclusion by rustc.
pub fn stage_fonts(assets: &[Asset], out_dir: &Path) -> Result<Vec<PathBuf>, LoadError> {
    assets
        .iter()
        .enumerate()
        .map(|(i, asset)| {
            let path = out_dir.join(format!("craft-font-{i}.bin"));
            std::fs::write(&path, asset.font_bytes()?).map_err(|error| at(&path, error))?;
            Ok(path)
        })
        .collect()
}

#[derive(Debug)]
struct CheckedFile {
    file: Mutex<File>,
    path: PathBuf,
    size: u64,
}

impl CheckedFile {
    fn read(&self, limit: u64) -> Result<Vec<u8>, LoadError> {
        let mut file = self
            .file
            .lock()
            .map_err(|error| at(&self.path, io::Error::other(error.to_string())))?;
        file.rewind().map_err(|error| at(&self.path, error))?;
        let mut bytes = Vec::new();
        (&mut *file)
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| at(&self.path, error))?;
        if bytes.len() as u64 > limit {
            return Err(invalid(
                &self.path,
                &format!("exceeds the {limit}-byte read limit"),
            ));
        }
        Ok(bytes)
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

fn regular_file(root: &File, relative: &str) -> Result<CheckedFile, LoadError> {
    let path = Path::new(relative);
    let tail = path
        .strip_prefix("fonts")
        .map_err(|_| invalid(path, "expected a path under fonts/"))?;
    if path.is_absolute()
        || relative.contains(['\\', ':'])
        || relative
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
        || !tail
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(invalid(
            path,
            "expected a checkout-relative path under fonts/ without traversal",
        ));
    }
    let mut dirs = tail.components();
    let name = dirs
        .next_back()
        .ok_or_else(|| invalid(path, "expected a file under fonts/"))?;
    let mut parent = root.try_clone().map_err(|error| at(path, error))?;
    for component in dirs {
        parent = open_dir_nofollow(&parent, component.as_ref()).map_err(|error| at(path, error))?;
    }
    let mut options = OpenOptions::new();
    options.read(true)._cap_fs_ext_follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_primitives::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = open(&parent, name.as_ref(), &options).map_err(|error| at(path, error))?;
    let metadata = file.metadata().map_err(|error| at(path, error))?;
    if !metadata.is_file() {
        return Err(invalid(path, "expected a regular file"));
    }
    Ok(CheckedFile {
        file: Mutex::new(file),
        path: path.to_owned(),
        size: metadata.len(),
    })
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
    let checkout = open_ambient_dir(dir, ambient_authority()).map_err(|error| at(dir, error))?;
    let fonts = dir.join("fonts");
    let root =
        open_dir_nofollow(&checkout, Path::new("fonts")).map_err(|error| at(&fonts, error))?;

    let manifest = regular_file(&root, "fonts/manifest.txt")?;
    let text = String::from_utf8(manifest.read(crate::parse::MAX_MANIFEST_BYTES as u64)?).map_err(
        |error| {
            at(
                &manifest.path,
                io::Error::new(io::ErrorKind::InvalidData, error),
            )
        },
    )?;
    let entries = parse_manifest(&text).map_err(LoadError::Manifest)?;
    let mut remaining = MAX_FONT_BYTES;
    let mut selected = Vec::new();
    for entry in entries {
        let font = regular_file(&root, &entry.file)?;
        remaining = remaining
            .checked_sub(font.size)
            .ok_or_else(|| invalid(&font.path, "manifest fonts exceed 64 MiB in total"))?;
        let licence = regular_file(&root, &entry.licence_file)?;
        if licence.size > MAX_LICENCE_BYTES {
            return Err(invalid(&licence.path, "licence exceeds 64 KiB"));
        }
        if select(&entry) {
            selected.push(Asset {
                entry,
                font,
                licence,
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
            "795ea3efa43d0872b63bf0067be97553b46983e4f075097669391e9d15388ecc"
        )
    }

    #[test]
    fn load_and_staging_reject_same_size_corruption() {
        let checkout = Checkout::new();
        checkout.manifest(&entry("A", "fonts/font.ttf", "fonts/OFL.txt"));
        let assets = checkout.all().unwrap();
        assert_eq!(crate::load(&checkout.0).unwrap()[0].1, b"font");

        fs::write(checkout.0.join("fonts/font.ttf"), b"edit").unwrap();
        let load_error = crate::load(&checkout.0).unwrap_err();
        let stage_error = stage_fonts(&assets, &checkout.0).unwrap_err();
        for error in [load_error, stage_error] {
            assert_eq!(error.to_string(), "fonts/font.ttf: SHA-256 mismatch");
        }
        assert!(!checkout.0.join("craft-font-0.bin").exists());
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

    #[cfg(unix)]
    #[test]
    fn staging_does_not_reopen_replaced_checkout_paths() {
        use std::os::unix::fs::symlink;
        let checkout = Checkout::new();
        checkout.manifest(&entry("A", "fonts/font.ttf", "fonts/OFL.txt"));
        let assets = checkout.all().unwrap();

        fs::rename(checkout.0.join("fonts"), checkout.0.join("original")).unwrap();
        fs::create_dir(checkout.0.join("outside")).unwrap();
        fs::write(checkout.0.join("outside/font.ttf"), b"evil").unwrap();
        fs::write(checkout.0.join("outside/OFL.txt"), b"outside").unwrap();
        symlink("outside", checkout.0.join("fonts")).unwrap();

        let snapshots = stage_fonts(&assets, &checkout.0).unwrap();
        assert_eq!(fs::read(&snapshots[0]).unwrap(), b"font");
        assert_eq!(assets[0].licence_bytes().unwrap(), b"licence");
        fs::write(checkout.0.join("original/font.ttf"), b"edit").unwrap();
        assert_eq!(fs::read(&snapshots[0]).unwrap(), b"font");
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
