//! Public links to fewd pages, built from the `PUBLIC_BASE_URL` setting.

use schemars::JsonSchema;
use serde::Serialize;

const UNSET_NOTE: &str =
    "PUBLIC_BASE_URL is not set on the fewd server, so this is a path and not a full link.";

/// A link to a fewd page, as returned beside a meal, prep session or recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LinkOut {
    /// Link to this item's page in the fewd web app. A path starting with `/`
    /// when the server has no public base URL.
    pub url: String,
    /// Present only when `url` is a path and not a full link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_note: Option<String>,
}

/// The public base URL of the fewd web app, when the server has one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicUrls {
    base: Option<String>,
}

impl PublicUrls {
    /// Reads the `PUBLIC_BASE_URL` value. `None`, an empty string and a
    /// whitespace-only string all mean unset. A set value must start with
    /// `http://` or `https://` and a host, and may not hold whitespace,
    /// a backslash, credentials, a path, a query or a fragment. Trailing slashes are
    /// trimmed. An error names the setting and the reason and never repeats
    /// the value, which may hold a secret.
    pub fn from_env_value(raw: Option<&str>) -> Result<Self, String> {
        let Some(trimmed) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(Self::default());
        };
        if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
            return Err("PUBLIC_BASE_URL must start with http:// or https://".to_string());
        }
        if trimmed.contains('\\') {
            return Err(
                "PUBLIC_BASE_URL must not contain a backslash, which URL parsers read as a slash"
                    .to_string(),
            );
        }
        let base = trimmed.trim_end_matches('/');
        let after_scheme = base.split_once("://").map_or("", |(_, rest)| rest);
        let host = after_scheme.split('/').next().unwrap_or("");
        if host.trim().is_empty() {
            return Err("PUBLIC_BASE_URL needs a host after the scheme".to_string());
        }
        if trimmed.contains(['?', '#']) {
            return Err("PUBLIC_BASE_URL must not contain a query or fragment".to_string());
        }
        if trimmed.chars().any(char::is_whitespace) {
            return Err("PUBLIC_BASE_URL must not contain whitespace".to_string());
        }
        let authority = host.split(['?', '#']).next().unwrap_or("");
        if authority.contains('@') {
            return Err(
                "PUBLIC_BASE_URL must not contain credentials, because every link would repeat them"
                    .to_string(),
            );
        }
        if after_scheme.contains('/') {
            return Err(
                "PUBLIC_BASE_URL must not contain a path, because the web app is served at the root"
                    .to_string(),
            );
        }
        if url::Url::parse(base).is_err() {
            return Err("PUBLIC_BASE_URL is not a valid URL".to_string());
        }
        Ok(Self {
            base: Some(base.to_string()),
        })
    }

    /// Link to a meal. A person name moves that person's serving to the top of the page.
    pub fn meal(&self, meal_id: &str, person_name: Option<&str>) -> LinkOut {
        let mut path = format!("/meals/{}", encode(meal_id));
        if let Some(name) = person_name {
            path.push_str("?person=");
            path.push_str(&encode(name));
        }
        self.link(path)
    }

    /// Link to a prep session.
    pub fn prep_session(&self, id: &str) -> LinkOut {
        self.link(format!("/prep/{}", encode(id)))
    }

    /// Link to a recipe.
    pub fn recipe(&self, slug: &str) -> LinkOut {
        self.link(format!("/recipes/{}", encode(slug)))
    }

    fn link(&self, path: String) -> LinkOut {
        match &self.base {
            Some(base) => LinkOut {
                url: format!("{base}{path}"),
                url_note: None,
            },
            None => LinkOut {
                url: path,
                url_note: Some(UNSET_NOTE.to_string()),
            },
        }
    }
}

/// Percent-encodes every byte outside the RFC 3986 unreserved set, so a value
/// is safe in a path segment and in a query value alike.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(raw: &str) -> PublicUrls {
        PublicUrls::from_env_value(Some(raw)).expect("valid base")
    }

    #[test]
    fn base_url_trailing_slash_is_trimmed() {
        let link = urls("https://home.example/").recipe("egg-bites");
        assert_eq!(link.url, "https://home.example/recipes/egg-bites");
        assert_eq!(link.url_note, None);
    }

    #[test]
    fn base_url_with_a_path_is_rejected() {
        for bad in [
            "https://home.example/fewd",
            "https://home.example/fewd/",
            "http://home.example:8080/a/b",
        ] {
            let err = PublicUrls::from_env_value(Some(bad)).unwrap_err();
            assert!(
                err.contains("PUBLIC_BASE_URL") && err.contains("path"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn base_url_with_only_trailing_slashes_is_not_a_path() {
        assert!(PublicUrls::from_env_value(Some("https://home.example///")).is_ok());
    }

    #[test]
    fn base_url_without_scheme_is_rejected() {
        for bad in ["home.example", "ftp://home.example", "/fewd"] {
            let err = PublicUrls::from_env_value(Some(bad)).unwrap_err();
            assert!(err.contains("PUBLIC_BASE_URL"), "{err}");
        }
    }

    #[test]
    fn blank_base_url_counts_as_unset() {
        for blank in [None, Some(""), Some("   ")] {
            let u = PublicUrls::from_env_value(blank).expect("blank is unset, not an error");
            assert_eq!(u, PublicUrls::default());
        }
    }

    #[test]
    fn meal_link_percent_encodes_the_person_name() {
        let link = urls("https://home.example").meal("m1", Some("Mary Ann"));
        assert_eq!(link.url, "https://home.example/meals/m1?person=Mary%20Ann");
        let link = urls("https://home.example").meal("m1", Some("Zoë & Co"));
        assert_eq!(
            link.url,
            "https://home.example/meals/m1?person=Zo%C3%AB%20%26%20Co"
        );
    }

    #[test]
    fn unset_base_returns_a_path_and_a_note() {
        let link = PublicUrls::default().meal("m1", None);
        assert_eq!(link.url, "/meals/m1");
        assert_eq!(link.url_note.as_deref(), Some(UNSET_NOTE));
    }

    fn rejected(raw: &str) -> String {
        PublicUrls::from_env_value(Some(raw)).expect_err(raw)
    }

    #[test]
    fn base_url_without_a_host_is_rejected() {
        for bad in ["https://", "http://", "https:///fewd", "https://  /x"] {
            let err = rejected(bad);
            assert!(
                err.contains("PUBLIC_BASE_URL") && err.contains("host"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn base_url_with_a_backslash_is_rejected() {
        for bad in [
            "https://home.example\\evil",
            "https://home.example\\@evil.example",
            "https://home.example\\",
        ] {
            let err = rejected(bad);
            assert!(
                err.contains("PUBLIC_BASE_URL") && err.contains("backslash"),
                "{bad}: {err}"
            );
            assert!(!err.contains("evil"), "{bad}: {err}");
        }
    }

    #[test]
    fn base_url_with_credentials_is_rejected() {
        for bad in [
            "https://user:secret@home.example",
            "https://user@home.example/",
            "http://:token@home.example:8080",
        ] {
            let err = rejected(bad);
            assert!(
                err.contains("PUBLIC_BASE_URL") && err.contains("credentials"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn base_url_errors_do_not_echo_the_value() {
        for bad in [
            "hunter2.example",
            "https://",
            "https://user:hunter2@home.example",
            "https://home.example/hunter2",
            "https://home.example?hunter2=1",
            "https://home .example/hunter2",
            "https://[hunter2",
        ] {
            let err = rejected(bad);
            assert!(!err.contains("hunter2"), "{bad}: {err}");
            assert!(err.contains("PUBLIC_BASE_URL"), "{bad}: {err}");
        }
    }

    #[test]
    fn base_url_with_a_query_or_fragment_is_rejected() {
        for bad in [
            "https://home.example?x=1",
            "https://home.example/#a",
            "https://h.example/fewd?",
        ] {
            let err = rejected(bad);
            assert!(
                err.contains("PUBLIC_BASE_URL") && err.contains("query"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn base_url_with_inner_whitespace_is_rejected() {
        for bad in [
            "https://home .example",
            "https://home.example/my fewd",
            "https://home.example/a\tb",
        ] {
            let err = rejected(bad);
            assert!(
                err.contains("PUBLIC_BASE_URL") && err.contains("whitespace"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn base_url_trailing_slashes_are_all_trimmed() {
        assert_eq!(
            urls("https://home.example//").recipe("egg-bites").url,
            "https://home.example/recipes/egg-bites"
        );
        assert_eq!(
            urls("  https://home.example:8080///  ")
                .recipe("egg-bites")
                .url,
            "https://home.example:8080/recipes/egg-bites"
        );
    }

    #[test]
    fn percent_encoder_escapes_reserved_characters() {
        for (raw, want) in [
            ("#", "%23"),
            ("?", "%3F"),
            ("/", "%2F"),
            ("%", "%25"),
            ("+", "%2B"),
        ] {
            assert_eq!(encode(raw), want);
        }
        assert_eq!(encode("a-b._~9Z"), "a-b._~9Z");
    }
}
