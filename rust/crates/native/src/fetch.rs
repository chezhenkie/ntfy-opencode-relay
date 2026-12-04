//! Install the bundled ntfy binary from the release folder.
//!
//! The release carries each upstream archive under `native/` beside the four
//! executables. Install copies the verified binary into `<root>/native`; a
//! binary whose checksum matches the pin is never touched again. Nothing is
//! downloaded here.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::archive;
use crate::pin::Asset;

const BUFFER_BYTES: usize = 64 * 1024;

/// The folder inside a release archive that holds the upstream archives.
pub const RELEASE_DIR: &str = "native";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The binary on disk already matched the pin.
    Current,
    /// The binary was verified and replaced.
    Installed,
}

#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn binary(&self, asset: &Asset) -> PathBuf {
        self.dir.join(&asset.binary)
    }

    /// True when the binary exists and matches the pinned binary checksum.
    pub fn current(&self, asset: &Asset) -> bool {
        match sha256_file(&self.binary(asset)) {
            Ok(hash) => hash.eq_ignore_ascii_case(&asset.binary_sha256),
            Err(_) => false,
        }
    }

    /// Installs from `<source>/native/<file>`, the layout of a release archive.
    pub fn install_from_release(&self, source: &Path, asset: &Asset) -> Result<Outcome, String> {
        if self.current(asset) {
            return Ok(Outcome::Current);
        }
        let archive = release_archive(source, asset);
        if !archive.is_file() {
            return Err(format!(
                "native: {} is missing; the release folder must carry the native archive",
                archive.display()
            ));
        }
        self.install_archive(asset, &archive)
    }

    /// Verifies `archive` against the pin, extracts its binary and verifies the
    /// extracted bytes. A checksum mismatch leaves the current binary
    /// untouched; a wrong binary is removed.
    pub fn install_archive(&self, asset: &Asset, archive: &Path) -> Result<Outcome, String> {
        let hash = sha256_file(archive)?;
        if !hash.eq_ignore_ascii_case(&asset.sha256) {
            return Err(format!(
                "native: {} checksum mismatch: got {hash}, pinned {}",
                archive.display(),
                asset.sha256
            ));
        }
        fs::create_dir_all(&self.dir)
            .map_err(|error| format!("native: {}: {error}", self.dir.display()))?;
        let binary = self.binary(asset);
        archive::extract_to(archive, asset.kind, &asset.binary, &binary)?;
        let binary_hash = sha256_file(&binary)?;
        if !binary_hash.eq_ignore_ascii_case(&asset.binary_sha256) {
            let _ = fs::remove_file(&binary);
            return Err(format!(
                "native: {} binary checksum mismatch: got {binary_hash}, pinned {}",
                binary.display(),
                asset.binary_sha256
            ));
        }
        Ok(Outcome::Installed)
    }
}

pub fn release_archive(source: &Path, asset: &Asset) -> PathBuf {
    source.join(RELEASE_DIR).join(&asset.file)
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("native: open {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; BUFFER_BYTES];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("native: read {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ntfy-native-fetch-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_with(member: &str, payload: &[u8]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut out);
            writer
                .start_file(member, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(payload).unwrap();
            writer.finish().unwrap();
        }
        out.into_inner()
    }

    fn fixture() -> (Vec<u8>, Asset) {
        let payload = zip_with("pkg/ntfy.exe", b"binary");
        let asset = Asset {
            os: "windows".to_string(),
            arch: "amd64".to_string(),
            file: "ntfy_test.zip".to_string(),
            sha256: hex(&Sha256::digest(&payload)),
            binary_sha256: hex(&Sha256::digest(b"binary")),
            binary: "ntfy.exe".to_string(),
            kind: archive::Kind::Zip,
        };
        (payload, asset)
    }

    /// A release folder with `native/<file>` in it.
    fn release(name: &str, payload: &[u8], asset: &Asset) -> PathBuf {
        let source = scratch(name);
        let native = source.join(RELEASE_DIR);
        fs::create_dir_all(&native).unwrap();
        fs::write(native.join(&asset.file), payload).unwrap();
        source
    }

    #[test]
    fn a_matching_binary_is_never_reinstalled() {
        let (payload, asset) = fixture();
        let source = release("current", &payload, &asset);
        let store = Store::new(scratch("current-root"));
        assert_eq!(
            store.install_from_release(&source, &asset).unwrap(),
            Outcome::Installed
        );
        assert!(store.current(&asset));
        assert_eq!(
            store.install_from_release(&source, &asset).unwrap(),
            Outcome::Current
        );
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_mismatched_archive_is_refused_and_keeps_the_old_binary() {
        let (payload, mut asset) = fixture();
        asset.sha256 =
            "0000000000000000000000000000000000000000000000000000000000000000".to_string();
        let source = release("mismatch", &payload, &asset);
        let root = scratch("mismatch-root");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("ntfy.exe"), b"old").unwrap();
        let store = Store::new(root.clone());
        let error = store.install_from_release(&source, &asset).unwrap_err();
        assert!(error.contains("checksum mismatch"), "{error}");
        assert_eq!(fs::read(root.join("ntfy.exe")).unwrap(), b"old");
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_wrong_binary_is_removed_after_extraction() {
        let (payload, mut asset) = fixture();
        asset.binary_sha256 =
            "1111111111111111111111111111111111111111111111111111111111111111".to_string();
        let source = release("wrong-binary", &payload, &asset);
        let root = scratch("wrong-binary-root");
        let store = Store::new(root.clone());
        let error = store.install_from_release(&source, &asset).unwrap_err();
        assert!(error.contains("binary checksum mismatch"), "{error}");
        assert!(!root.join("ntfy.exe").exists());
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_archive_names_the_release_path() {
        let (_payload, asset) = fixture();
        let source = scratch("missing");
        let store = Store::new(scratch("missing-root"));
        let error = store.install_from_release(&source, &asset).unwrap_err();
        assert!(error.contains("native"), "{error}");
        assert!(error.contains(&asset.file), "{error}");
        let _ = fs::remove_dir_all(&source);
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn the_hash_matches_a_known_digest() {
        let dir = scratch("hash");
        let path = dir.join("empty");
        fs::write(&path, b"").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
