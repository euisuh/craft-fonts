use craft_fonts::Entry;
use craft_fonts::checkout::select_checkout;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [dir] if dir != "--upstream" && dir != "--sbom" => audit(Path::new(dir), false, false),
        [flag, dir] if flag == "--upstream" => audit(Path::new(dir), true, false),
        [flag, dir] if flag == "--sbom" => audit(Path::new(dir), false, true),
        _ => Err("usage: font-audit [--upstream | --sbom] CHECKOUT".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("font-audit: {error}");
            ExitCode::FAILURE
        }
    }
}

fn audit(dir: &Path, upstream: bool, sbom: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut components = Vec::new();
    for asset in select_checkout(Some(dir), true, |_| true)? {
        let font = &asset.entry;
        let file = &font.file;
        if !pinned_source(&font.source) {
            return Err(format!("{file}: expected a pinned raw GitHub artifact URL").into());
        }
        let bytes = asset.font_bytes()?;
        let licence_bytes = asset.licence_bytes()?;
        let (licence_url, licence_sha256) = verify_licence(font, &licence_bytes)?;
        if upstream {
            compare_upstream(&font.source, &bytes).map_err(|error| format!("{file}: {error}"))?;
            compare_upstream(licence_url, &licence_bytes)
                .map_err(|error| format!("{}: {error}", font.licence_file))?;
        }
        if sbom {
            components.push(json!({
                "type": "file",
                "bom-ref": file,
                "name": file,
                "hashes": [{"alg": "SHA-256", "content": font.sha256}],
                "licenses": [{"license": {"id": font.licence}}],
                "externalReferences": [
                    {"type": "distribution", "url": font.source},
                    {"type": "license", "url": licence_url, "hashes": [
                        {"alg": "SHA-256", "content": licence_sha256}
                    ]}
                ],
                "properties": [
                    {"name": "craft-fonts:family", "value": font.family},
                    {"name": "craft-fonts:style", "value": font.style},
                    {"name": "craft-fonts:scripts", "value": font.scripts.join(",")},
                    {"name": "craft-fonts:licence-file", "value": font.licence_file}
                ]
            }));
        } else {
            println!(
                "{file} | {} | {} | {}",
                font.licence, font.licence_file, font.source
            );
        }
    }
    if sbom {
        use std::io::Write as _;
        let mut stdout = io::stdout().lock();
        serde_json::to_writer_pretty(
            &mut stdout,
            &json!({
                "$schema": "https://cyclonedx.org/schema/bom-1.6.schema.json",
                "bomFormat": "CycloneDX",
                "specVersion": "1.6",
                "version": 1,
                "components": components
            }),
        )?;
        writeln!(stdout)?;
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn verify_licence(font: &Entry, bytes: &[u8]) -> Result<(&'static str, &'static str), String> {
    let pin = include_str!("licence-pins.txt").lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (Some(source), Some(path), Some(url), Some(digest), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return None;
        };
        (font.source == source && font.licence_file == path && pinned_source(url))
            .then_some((url, digest))
    });
    let Some((url, digest)) = pin else {
        return Err(format!(
            "{}: no licence pin for {}",
            font.file, font.licence_file
        ));
    };
    if font.licence != "OFL-1.1" || sha256(bytes) != digest {
        return Err(format!(
            "{}: licence differs from pinned OFL-1.1 text",
            font.licence_file
        ));
    }
    Ok((url, digest))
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
            "file differs from pinned upstream artifact",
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
    fn rejects_truncated_and_swapped_licences() {
        let assets =
            select_checkout(Some(&craft_fonts_tests::repo_root()), true, |_| true).unwrap();
        let gothic = assets
            .iter()
            .find(|a| a.entry.family == "BIZ UDPGothic")
            .unwrap();
        let mincho = assets
            .iter()
            .find(|a| a.entry.family == "BIZ UDMincho")
            .unwrap();
        assert!(verify_licence(&gothic.entry, &gothic.licence_bytes().unwrap()).is_ok());
        assert!(verify_licence(&gothic.entry, b"SIL OPEN FONT LICENSE Version 1.1").is_err());
        assert!(verify_licence(&gothic.entry, &mincho.licence_bytes().unwrap()).is_err());
    }

    #[test]
    fn rejects_an_unapproved_font_at_the_same_revision() {
        let asset = select_checkout(Some(&craft_fonts_tests::repo_root()), true, |_| true)
            .unwrap()
            .into_iter()
            .find(|a| a.entry.family == "BIZ UDMincho")
            .unwrap();
        let licence = asset.licence_bytes().unwrap();
        let mut font = asset.entry;
        let (revision, _) = font.source.split_once("/ofl/").unwrap();
        font.source = format!("{revision}/ofl/anotherfamily/AnotherFamily.ttf");
        assert!(pinned_source(&font.source));
        assert!(verify_licence(&font, &licence).is_err());
    }

    #[test]
    fn bundled_checkout_passes_offline_audit() {
        audit(&craft_fonts_tests::repo_root(), false, false).unwrap();
    }
}
