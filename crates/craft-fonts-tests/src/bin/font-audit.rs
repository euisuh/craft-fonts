use craft_fonts::checkout::select_checkout;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [dir] if dir != "--upstream" => audit(Path::new(dir), false),
        [flag, dir] if flag == "--upstream" => audit(Path::new(dir), true),
        _ => Err("usage: font-audit [--upstream] CHECKOUT".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("font-audit: {error}");
            ExitCode::FAILURE
        }
    }
}

fn audit(dir: &Path, upstream: bool) -> Result<(), Box<dyn std::error::Error>> {
    for asset in select_checkout(Some(dir), true, |_| true)? {
        let font = &asset.entry;
        let file = &font.file;
        if !pinned_source(&font.source) {
            return Err(format!("{file}: expected a pinned raw GitHub artifact URL").into());
        }
        let bytes = asset.font_bytes()?;
        let digest = Sha256::digest(&bytes);
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        if hex != font.sha256 {
            return Err(format!("{file}: SHA-256 mismatch").into());
        }
        let licence = String::from_utf8(asset.licence_bytes()?)?;
        if font.licence != "OFL-1.1" || !licence.contains("SIL OPEN FONT LICENSE Version 1.1") {
            return Err(format!("{file}: expected OFL-1.1 text in {}", font.licence_file).into());
        }
        if upstream {
            compare_upstream(&font.source, &bytes).map_err(|error| format!("{file}: {error}"))?;
        }
        println!(
            "{file} | {} | {} | {}",
            font.licence, font.licence_file, font.source
        );
    }
    Ok(())
}

fn pinned_source(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://raw.githubusercontent.com/") else {
        return false;
    };
    let mut parts = path.split('/');
    let (Some(owner), Some(repo), Some(commit)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let segment = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    segment(owner)
        && segment(repo)
        && commit.len() == 40
        && commit
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && parts.clone().next().is_some()
        && parts.all(|s| segment(&s.replace("%5B", "_").replace("%5D", "_").replace(',', "_")))
}

fn compare_upstream(url: &str, local: &[u8]) -> io::Result<()> {
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--globoff",
            "--proto",
            "=https",
            "--max-time",
            "60",
            "--",
            url,
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut downloaded = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing curl stdout"))
        .and_then(|stdout| {
            stdout
                .take(local.len() as u64 + 1)
                .read_to_end(&mut downloaded)
        });
    let status = child.wait()?;
    read?;
    if downloaded.len() > local.len() {
        return Err(io::Error::other(
            "upstream artifact exceeds local file size",
        ));
    }
    if !status.success() {
        return Err(io::Error::other(format!("curl failed with {status}")));
    }
    if downloaded != local {
        return Err(io::Error::other(
            "font differs from pinned upstream artifact",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pinned_artifacts_are_accepted() {
        for font in craft_fonts::FONTS {
            assert!(pinned_source(font.source), "{}", font.source);
        }
        assert!(!pinned_source(
            "https://raw.githubusercontent.com/google/fonts/main/font.ttf"
        ));
        assert!(!pinned_source(
            "https://example.com/google/fonts/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/font.ttf"
        ));
        assert!(!pinned_source(
            "https://raw.githubusercontent.com/google/fonts/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/../font.ttf"
        ));
    }

    #[test]
    fn bundled_checkout_passes_offline_audit() {
        audit(&craft_fonts_tests::repo_root(), false).unwrap();
    }
}
