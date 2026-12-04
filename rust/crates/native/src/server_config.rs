//! The ntfy server config the relay writes beside its own config.
//!
//! One file, rewritten on every install and on a native start, so it always
//! matches the relay's view: loopback listen, data under the native directory,
//! deny-all auth, no signup, no FCM. The auth database and the token live
//! beside it; `ntfy-auth` writes the principal.

use std::path::{Path, PathBuf};

pub const CACHE_DURATION: &str = "72h";
pub const TOTAL_SIZE_LIMIT: &str = "1G";
pub const FILE_SIZE_LIMIT: &str = "40M";
pub const BURST: u32 = 120;
pub const REPLENISH: &str = "5s";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `host:port` ntfy binds; the relay's client and the front target it.
    pub listen: String,
    pub data_dir: PathBuf,
    /// Set only for a public HTTPS origin. Behind the relay front the value is
    /// none and ntfy derives URLs from the forwarded Host header.
    pub base_url: Option<String>,
    pub behind_proxy: bool,
}

impl Settings {
    pub fn cache_file(&self) -> PathBuf {
        self.data_dir.join("cache.db")
    }

    pub fn auth_file(&self) -> PathBuf {
        self.data_dir.join("auth.db")
    }

    pub fn render(&self) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("# Written by ntfy-relay. Edits are replaced on install and start.\n");
        out.push_str(&format!(
            "listen-http: \"{}\"\n",
            self.listen.replace('"', "")
        ));
        if let Some(base_url) = &self.base_url {
            out.push_str(&format!("base-url: \"{}\"\n", base_url.replace('"', "")));
        }
        out.push_str(&format!("behind-proxy: {}\n", self.behind_proxy));
        out.push_str("upstream-base-url: \"\"\n");
        out.push_str(&format!("cache-file: {}\n", quote(&self.cache_file())));
        out.push_str(&format!("cache-duration: \"{CACHE_DURATION}\"\n"));
        // Attachments stay in the cache database: a separate attachment
        // directory makes ntfy demand a base-url, and behind the front ntfy
        // derives absolute links from the forwarded Host header instead.
        out.push_str(&format!(
            "attachment-total-size-limit: \"{TOTAL_SIZE_LIMIT}\"\n"
        ));
        out.push_str(&format!(
            "attachment-file-size-limit: \"{FILE_SIZE_LIMIT}\"\n"
        ));
        out.push_str(&format!("auth-file: {}\n", quote(&self.auth_file())));
        out.push_str("auth-default-access: deny-all\n");
        out.push_str("enable-signup: false\n");
        out.push_str(&format!("visitor-request-limit-burst: {BURST}\n"));
        out.push_str(&format!(
            "visitor-request-limit-replenish: \"{REPLENISH}\"\n"
        ));
        // Every proxied request arrives from the loopback front, so the visitor
        // limit would either throttle the whole relay or nothing; exempt the
        // loopback and keep the burst for a direct client on 8811.
        out.push_str("visitor-request-limit-exempt-hosts: \"127.0.0.1,::1\"\n");
        out.push_str("log-level: info\n");
        out.push_str("log-format: text\n");
        out
    }
}

/// A YAML single-quoted scalar: no escapes except a doubled quote, so a
/// Windows path is written literally.
fn quote(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\'', "''");
    format!("'{text}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            listen: "127.0.0.1:8811".to_string(),
            data_dir: PathBuf::from("/srv/native/data"),
            base_url: None,
            behind_proxy: false,
        }
    }

    #[test]
    fn the_listen_address_and_loopback_limits_are_explicit() {
        let text = settings().render();
        assert!(text.contains("listen-http: \"127.0.0.1:8811\"\n"), "{text}");
        assert!(text.contains("auth-default-access: deny-all\n"), "{text}");
        assert!(text.contains("enable-signup: false\n"), "{text}");
        assert!(
            text.contains("visitor-request-limit-exempt-hosts: \"127.0.0.1,::1\"\n"),
            "{text}"
        );
        assert!(!text.contains("\nbase-url:"), "{text}");
        assert!(text.contains("behind-proxy: false\n"), "{text}");
    }

    #[test]
    fn paths_stay_under_the_native_data_directory() {
        let text = settings().render();
        let cache = settings().cache_file().display().to_string();
        let auth = settings().auth_file().display().to_string();
        assert!(text.contains(&format!("cache-file: '{cache}'\n")), "{text}");
        assert!(text.contains(&format!("auth-file: '{auth}'\n")), "{text}");
        // No separate attachment directory: it would require a base-url.
        assert!(!text.contains("attachment-cache-dir"), "{text}");
    }

    #[test]
    fn a_base_url_is_written_only_when_set() {
        let mut values = settings();
        values.base_url = Some("https://ntfy.example".to_string());
        values.behind_proxy = true;
        let text = values.render();
        assert!(
            text.contains("base-url: \"https://ntfy.example\"\n"),
            "{text}"
        );
        assert!(text.contains("behind-proxy: true\n"), "{text}");
    }

    #[test]
    fn a_path_with_a_space_or_quote_stays_one_scalar() {
        let mut values = settings();
        values.data_dir = PathBuf::from("C:/Program Files/ntfy's data");
        let text = values.render();
        let cache = values
            .cache_file()
            .display()
            .to_string()
            .replace('\'', "''");
        assert!(text.contains(&format!("cache-file: '{cache}'\n")), "{text}");
        // One line, so the YAML value cannot swallow the next key.
        let line = text
            .lines()
            .find(|line| line.starts_with("cache-file:"))
            .unwrap();
        assert_eq!(line.matches('\'').count(), 4);
    }
}
