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
    /// The deployment base URL, used for absolute attachment links. ntfy
    /// refuses the attachment keys without it; none disables attachments.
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

    /// ntfy disables attachments when this folder is unset; it does not store
    /// them in `cache.db`.
    pub fn attachment_dir(&self) -> PathBuf {
        self.data_dir.join("attachments")
    }

    pub fn render(&self) -> String {
        let mut out = String::with_capacity(1024);
        out.push_str("# Written by ntfy-relay. Edits are replaced on install and start.\n");
        out.push_str(&format!("listen-http: \"{}\"\n", scalar(&self.listen)));
        if let Some(base_url) = &self.base_url {
            out.push_str(&format!("base-url: \"{}\"\n", scalar(base_url)));
        }
        out.push_str(&format!("behind-proxy: {}\n", self.behind_proxy));
        out.push_str("upstream-base-url: \"\"\n");
        out.push_str(&format!("cache-file: {}\n", quote(&self.cache_file())));
        out.push_str(&format!("cache-duration: \"{CACHE_DURATION}\"\n"));
        // ntfy refuses to start with an attachment directory and no base-url,
        // so attachments follow the deployment base URL. Without one the keys
        // stay out and attachments are disabled; the relay restarts the child
        // when the deploy config writes a new base URL.
        if self.base_url.is_some() {
            out.push_str(&format!(
                "attachment-cache-dir: {}\n",
                quote(&self.attachment_dir())
            ));
            out.push_str(&format!(
                "attachment-expiry-duration: \"{CACHE_DURATION}\"\n"
            ));
            out.push_str(&format!(
                "attachment-total-size-limit: \"{TOTAL_SIZE_LIMIT}\"\n"
            ));
            out.push_str(&format!(
                "attachment-file-size-limit: \"{FILE_SIZE_LIMIT}\"\n"
            ));
        }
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

/// A double-quoted YAML value with no control characters. A value that could
/// carry a newline cannot start a second key; the quotes are stripped for the
/// same reason. The value is local config, so cleaning is enough.
fn scalar(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '"')
        .collect()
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
        // Without a deployment base URL ntfy refuses the attachment keys.
        assert!(!text.contains("attachment-cache-dir"), "{text}");
    }

    #[test]
    fn a_base_url_enables_attachments_with_the_container_limits() {
        let mut values = settings();
        values.base_url = Some("http://100.64.0.10:8810".to_string());
        let text = values.render();
        let attachments = values.attachment_dir().display().to_string();
        assert!(
            text.contains(&format!("attachment-cache-dir: '{attachments}'\n")),
            "{text}"
        );
        assert!(
            text.contains("attachment-expiry-duration: \"72h\"\n"),
            "{text}"
        );
        assert!(
            text.contains("attachment-total-size-limit: \"1G\"\n"),
            "{text}"
        );
        assert!(
            text.contains("attachment-file-size-limit: \"40M\"\n"),
            "{text}"
        );
        assert!(
            text.contains("base-url: \"http://100.64.0.10:8810\"\n"),
            "{text}"
        );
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
    fn a_control_character_cannot_start_a_second_key() {
        let mut values = settings();
        values.listen = "127.0.0.1:8811\nbase-url: evil".to_string();
        values.base_url = Some("http://100.64.0.10:8810\rlisten-http: evil".to_string());
        let text = values.render();
        assert!(
            text.contains("listen-http: \"127.0.0.1:8811base-url: evil\"\n"),
            "{text}"
        );
        assert!(
            text.contains("base-url: \"http://100.64.0.10:8810listen-http: evil\"\n"),
            "{text}"
        );
        assert!(!text.lines().any(|line| line == "base-url: evil"), "{text}");
        assert!(
            !text.lines().any(|line| line == "listen-http: evil"),
            "{text}"
        );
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
