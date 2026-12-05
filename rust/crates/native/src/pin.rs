//! The upstream ntfy release we redistribute, read from `ntfy-pin.json`.
//!
//! The pin file is the single source: the release job reads the same values to
//! download and verify the archives it bundles, and this crate reads them to
//! verify and install an archive from the release folder. There is no upstream
//! URL here; a start or an install never fetches from the network.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::archive::Kind;

const PIN_TEXT: &str = include_str!("../ntfy-pin.json");

#[derive(Debug, Deserialize)]
struct PinFile {
    version: String,
    assets: Vec<Asset>,
}

/// One redistributed archive. `file` is the archive name inside the release's
/// `native/` folder; `binary` is the member name inside the archive, which is
/// also the name on disk.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub os: String,
    pub arch: String,
    pub file: String,
    pub sha256: String,
    #[serde(rename = "binarySha256")]
    pub binary_sha256: String,
    pub binary: String,
    pub kind: Kind,
}

fn pin() -> &'static PinFile {
    static PIN: OnceLock<PinFile> = OnceLock::new();
    PIN.get_or_init(|| {
        serde_json::from_str(PIN_TEXT)
            .expect("ntfy-pin.json is embedded at build time and must parse")
    })
}

pub fn version() -> &'static str {
    &pin().version
}

pub fn all() -> &'static [Asset] {
    &pin().assets
}

pub fn for_platform(os: &str, arch: &str) -> Option<&'static Asset> {
    all()
        .iter()
        .find(|asset| asset.os == os && asset.arch == arch)
}

/// The pin's label for a Rust target architecture. The pin uses the upstream
/// release names, which are the ones inside the archives.
pub fn arch_label(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("amd64"),
        "aarch64" | "arm64" => Some("arm64"),
        _ => None,
    }
}

/// The asset for the running target. An unsupported target is a hard error:
/// there is no fallback archive and no build-from-source path.
pub fn current() -> Result<&'static Asset, String> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let label = arch_label(arch)
        .ok_or_else(|| format!("native ntfy: no {} asset for {os}/{arch}", version()))?;
    for_platform(os, label)
        .ok_or_else(|| format!("native ntfy: no {} asset for {os}/{arch}", version()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_parses_and_covers_the_release_targets() {
        assert_eq!(version(), "2.38.2");
        assert_eq!(all().len(), 2);
        assert_eq!(
            for_platform("windows", "amd64").map(|asset| asset.binary.as_str()),
            Some("ntfy.exe")
        );
        assert_eq!(
            for_platform("linux", "amd64").map(|asset| asset.binary.as_str()),
            Some("ntfy")
        );
        assert_eq!(for_platform("linux", "arm64"), None);
        assert_eq!(for_platform("darwin", "aarch64"), None);
    }

    #[test]
    fn the_pin_labels_map_the_rust_architectures() {
        assert_eq!(arch_label("x86_64"), Some("amd64"));
        assert_eq!(arch_label("aarch64"), Some("arm64"));
        assert_eq!(arch_label("arm64"), Some("arm64"));
        assert_eq!(arch_label("riscv64"), None);
        // The running target resolves to the same row by label as by name.
        let asset = current().unwrap();
        assert_eq!(asset.os, std::env::consts::OS);
        assert_eq!(
            Some(asset.arch.as_str()),
            arch_label(std::env::consts::ARCH),
            "{}",
            asset.arch
        );
        assert_eq!(for_platform(&asset.os, &asset.arch), Some(asset));
    }

    #[test]
    fn every_file_name_carries_the_pinned_version_and_one_kind() {
        for asset in all() {
            assert!(
                asset.file.starts_with(&format!("ntfy_{}_", version())),
                "{}",
                asset.file
            );
            assert_eq!(
                Kind::from_file_name(&asset.file),
                Some(asset.kind),
                "{}",
                asset.file
            );
            assert_eq!(asset.sha256.len(), 64, "{}", asset.file);
            assert_eq!(asset.binary_sha256.len(), 64, "{}", asset.file);
            assert!(asset.sha256.chars().all(|ch| ch.is_ascii_hexdigit()));
            assert!(asset.binary_sha256.chars().all(|ch| ch.is_ascii_hexdigit()));
            assert_ne!(asset.sha256, asset.binary_sha256);
        }
    }

    #[test]
    fn no_asset_is_listed_twice() {
        for (index, asset) in all().iter().enumerate() {
            for other in &all()[index + 1..] {
                assert_ne!(asset.file, other.file);
                assert_ne!((&asset.os, &asset.arch), (&other.os, &other.arch));
            }
        }
    }
}
