//! Archive extraction: take one named binary out of a release archive.
//!
//! The archive is verified by its pinned checksum before this runs, so the
//! member is trusted; the size cap stays as a guard against a corrupt file
//! being written out in full.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum Kind {
    #[serde(rename = "zip")]
    Zip,
    #[serde(rename = "tar.gz")]
    TarGz,
}

impl Kind {
    pub fn from_file_name(name: &str) -> Option<Self> {
        if name.ends_with(".zip") {
            Some(Self::Zip)
        } else if name.ends_with(".tar.gz") {
            Some(Self::TarGz)
        } else {
            None
        }
    }
}

/// The extracted binary may not exceed this size. The pinned 2.38.2 binaries
/// are 77 MB, so this leaves room for a larger release without being a bomb
/// sized limit.
pub const MAX_MEMBER_BYTES: u64 = 512 * 1024 * 1024;

/// Extracts the first member whose file name equals `member` into a temporary
/// sibling of `dest` and returns that path. The caller verifies the bytes and
/// commits them, so a failed or wrong extraction never touches the path the
/// relay starts.
pub fn extract_to_temp(
    archive: &Path,
    kind: Kind,
    member: &str,
    dest: &Path,
) -> Result<PathBuf, String> {
    let temporary = temporary_path(dest);
    let result = match kind {
        Kind::Zip => copy_zip_member(archive, member, &temporary),
        Kind::TarGz => copy_tar_member(archive, member, &temporary),
    };
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = fs::metadata(&temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("extract: {}: {error}", temporary.display()));
    }
    Ok(temporary)
}

/// Renames a verified temporary file onto `dest` and marks it executable on
/// Unix. The caller has already moved any file at `dest` aside.
pub fn commit(temporary: &Path, dest: &Path) -> Result<(), String> {
    fs::rename(temporary, dest).map_err(|error| {
        let _ = fs::remove_file(temporary);
        format!("extract: rename to {}: {error}", dest.display())
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dest, fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("extract: mode of {}: {error}", dest.display()))?;
    }
    Ok(())
}

fn temporary_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ntfy".to_string());
    dest.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
}

fn copy_zip_member(archive: &Path, member: &str, out: &Path) -> Result<(), String> {
    let file = File::open(archive)
        .map_err(|error| format!("extract: open {}: {error}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|error| format!("extract: {}: {error}", archive.display()))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| format!("extract: entry {index}: {error}"))?;
        let matches = {
            let name = entry
                .name()
                .map_err(|error| format!("extract: entry {index} name: {error}"))?;
            base_name(name.as_ref()) == member
        };
        if !matches {
            continue;
        }
        if entry.is_dir() {
            continue;
        }
        if entry.size() > MAX_MEMBER_BYTES {
            return Err(format!(
                "extract: {member} is {} bytes, over the cap",
                entry.size()
            ));
        }
        return write_member(&mut entry, out, member);
    }
    Err(format!("extract: {} has no {member}", archive.display()))
}

fn copy_tar_member(archive: &Path, member: &str, out: &Path) -> Result<(), String> {
    let file = File::open(archive)
        .map_err(|error| format!("extract: open {}: {error}", archive.display()))?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(decoder);
    let entries = tar
        .entries()
        .map_err(|error| format!("extract: {}: {error}", archive.display()))?;
    for entry in entries {
        let mut entry = entry.map_err(|error| format!("extract: entry: {error}"))?;
        let path = entry
            .path()
            .map_err(|error| format!("extract: entry path: {error}"))?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name != member {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let size = entry.size();
        if size > MAX_MEMBER_BYTES {
            return Err(format!("extract: {member} is {size} bytes, over the cap"));
        }
        return write_member(&mut entry, out, member);
    }
    Err(format!("extract: {} has no {member}", archive.display()))
}

fn write_member(reader: &mut impl Read, out: &Path, member: &str) -> Result<(), String> {
    let mut writer =
        File::create(out).map_err(|error| format!("extract: create {}: {error}", out.display()))?;
    let written = io::copy(&mut reader.take(MAX_MEMBER_BYTES + 1), &mut writer)
        .map_err(|error| format!("extract: write {member}: {error}"))?;
    if written == 0 {
        return Err(format!("extract: {member} is empty"));
    }
    if written > MAX_MEMBER_BYTES {
        return Err(format!("extract: {member} is over the cap"));
    }
    Ok(())
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Reads and extracts from an in-memory archive. Tests use it; production
/// streams from the file so a release archive is never held in memory.
#[cfg(test)]
fn extract_memory(archive: &[u8], kind: Kind, member: &str, dest: &Path) -> Result<(), String> {
    let temporary = temporary_path(dest);
    let result = match kind {
        Kind::Zip => {
            let cursor = io::Cursor::new(archive);
            let mut zip = zip::ZipArchive::new(cursor)
                .map_err(|error| format!("extract: memory zip: {error}"))?;
            let mut found = None;
            for index in 0..zip.len() {
                let entry = zip
                    .by_index(index)
                    .map_err(|error| format!("extract: entry {index}: {error}"))?;
                let matches = entry
                    .name()
                    .map(|name| base_name(name.as_ref()) == member)
                    .unwrap_or(false);
                if matches && !entry.is_dir() {
                    found = Some(index);
                    break;
                }
            }
            match found {
                Some(index) => {
                    let mut entry = zip
                        .by_index(index)
                        .map_err(|error| format!("extract: entry {index}: {error}"))?;
                    write_member(&mut entry, &temporary, member)
                }
                None => Err(format!("extract: archive has no {member}")),
            }
        }
        Kind::TarGz => {
            let decoder = flate2::read::GzDecoder::new(io::Cursor::new(archive));
            let mut tar = tar::Archive::new(decoder);
            let entries = tar
                .entries()
                .map_err(|error| format!("extract: memory tar: {error}"))?;
            let mut done = None;
            for entry in entries {
                let mut entry = entry.map_err(|error| format!("extract: entry: {error}"))?;
                let path = entry
                    .path()
                    .map_err(|error| format!("extract: entry path: {error}"))?
                    .to_path_buf();
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name != member {
                    continue;
                }
                done = Some(write_member(&mut entry, &temporary, member));
                break;
            }
            done.unwrap_or_else(|| Err(format!("extract: archive has no {member}")))
        }
    };
    match result {
        Ok(()) => {
            let _ = fs::remove_file(dest);
            commit(&temporary, dest)
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ntfy-native-archive-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_with(member: &str, payload: &[u8]) -> Vec<u8> {
        let mut out = io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut out);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file(member, options).unwrap();
            writer.write_all(payload).unwrap();
            writer.finish().unwrap();
        }
        out.into_inner()
    }

    fn tar_with(member: &str, payload: &[u8]) -> Vec<u8> {
        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, member, payload).unwrap();
            builder.finish().unwrap();
        }
        let mut out = Vec::new();
        {
            let mut encoder = flate2::write::GzEncoder::new(&mut out, flate2::Compression::fast());
            encoder.write_all(&tar_bytes).unwrap();
            encoder.finish().unwrap();
        }
        out
    }

    #[test]
    fn kind_comes_from_the_file_name() {
        assert_eq!(Kind::from_file_name("a.zip"), Some(Kind::Zip));
        assert_eq!(Kind::from_file_name("a.tar.gz"), Some(Kind::TarGz));
        assert_eq!(Kind::from_file_name("a.tar"), None);
    }

    #[test]
    fn a_zip_member_is_extracted() {
        let dir = scratch("zip");
        let archive = zip_with("ntfy_2.38.2_windows_amd64/ntfy.exe", b"binary");
        let dest = dir.join("ntfy.exe");
        extract_memory(&archive, Kind::Zip, "ntfy.exe", &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"binary");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tar_member_is_extracted() {
        let dir = scratch("tar");
        let archive = tar_with("ntfy_2.38.2_linux_amd64/ntfy", b"binary");
        let dest = dir.join("ntfy");
        extract_memory(&archive, Kind::TarGz, "ntfy", &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"binary");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_member_is_an_error_and_leaves_nothing() {
        let dir = scratch("missing");
        let archive = zip_with("ntfy_2.38.2_windows_amd64/README.md", b"readme");
        let dest = dir.join("ntfy.exe");
        let error = extract_memory(&archive, Kind::Zip, "ntfy.exe", &dest).unwrap_err();
        assert!(error.contains("no ntfy.exe"), "{error}");
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extraction_replaces_an_existing_binary() {
        let dir = scratch("replace");
        let dest = dir.join("ntfy");
        fs::write(&dest, b"old").unwrap();
        let archive = tar_with("pkg/ntfy", b"new");
        extract_memory(&archive, Kind::TarGz, "ntfy", &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_member_is_rejected() {
        let dir = scratch("empty");
        let archive = zip_with("pkg/ntfy.exe", b"");
        let error =
            extract_memory(&archive, Kind::Zip, "ntfy.exe", &dir.join("ntfy.exe")).unwrap_err();
        assert!(error.contains("empty"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }
}
