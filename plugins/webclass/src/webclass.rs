use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;
use serde_json::Value;
use yadori_plugin_sdk::auth::{AuthFailureKind, redact_secrets};

use crate::html::{
    extract_acs_token, extract_acs_token_from_url, extract_forms, extract_frames,
    looks_like_login_html,
};

pub const DEFAULT_WEBCLASS_PATH: &str = "webclass";
const MAX_REDIRECTS: usize = 5;
const MAX_FRAME_DEPTH: usize = 3;
const MAX_FRAMES_PER_PAGE: usize = 4;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MULTIPART_BOUNDARY: &str = "----YadoriWebClassBoundary7f9c2a4e";

#[derive(Debug, Clone)]
pub struct HttpResp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub trait HttpClient {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> Result<HttpResp, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebClassError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    NotConfigured(&'static str),
    InvalidInput(String),
    SessionExpired { pre_dispatch: bool },
    AuthFailed,
    CrossHostRedirect,
    TooManyRedirects,
    Http(u16),
    Transport(String),
    Decode,
}

impl WebClassError {
    pub fn auth_failure_kind(&self) -> AuthFailureKind {
        match self {
            Self::SessionExpired { pre_dispatch: true } => {
                AuthFailureKind::PreDispatchTokenRejected
            }
            Self::SessionExpired {
                pre_dispatch: false,
            } => AuthFailureKind::TokenRejected,
            _ => AuthFailureKind::NotAuth,
        }
    }
}

impl fmt::Display for WebClassError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include raw response bodies, URLs, cookies, passwords, or tokens.
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid WebClass configuration: {msg}"),
            Self::InvalidSite(msg) => write!(f, "invalid WebClass site selection: {msg}"),
            Self::NotConfigured(msg) => write!(f, "WebClass plugin not configured: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::SessionExpired { .. } => f.write_str("WebClass session expired or rejected"),
            Self::AuthFailed => f.write_str("WebClass login failed"),
            Self::CrossHostRedirect => {
                f.write_str("blocked cross-host redirect to protect WebClass session credentials")
            }
            Self::TooManyRedirects => f.write_str("too many WebClass redirects"),
            Self::Http(status) => write!(f, "WebClass returned HTTP {status}"),
            Self::Transport(msg) => write!(f, "WebClass transport failed: {msg}"),
            Self::Decode => f.write_str("invalid WebClass response"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SiteSlot {
    Primary,
    Site2,
    Site3,
    Site4,
}

impl SiteSlot {
    pub const fn slot_name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Site2 => "site_2",
            Self::Site3 => "site_3",
            Self::Site4 => "site_4",
        }
    }

    /// Returns `(session_cookie, username, password, api_token)`.
    pub const fn secret_keys(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Primary => (
                "webclass_session_cookie",
                "webclass_username",
                "webclass_password",
                "webclass_api_token",
            ),
            Self::Site2 => (
                "site_2_webclass_session_cookie",
                "site_2_webclass_username",
                "site_2_webclass_password",
                "site_2_webclass_api_token",
            ),
            Self::Site3 => (
                "site_3_webclass_session_cookie",
                "site_3_webclass_username",
                "site_3_webclass_password",
                "site_3_webclass_api_token",
            ),
            Self::Site4 => (
                "site_4_webclass_session_cookie",
                "site_4_webclass_username",
                "site_4_webclass_password",
                "site_4_webclass_api_token",
            ),
        }
    }

    fn matches_selector(self, selector_lower: &str) -> bool {
        if self.slot_name() == selector_lower {
            return true;
        }
        self == Self::Primary && selector_lower == "site_1"
    }

    fn is_reserved_name(selector_lower: &str) -> bool {
        matches!(
            selector_lower,
            "primary" | "site_1" | "site_2" | "site_3" | "site_4"
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct WebClassCredentials {
    pub session_cookie: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub api_token: Option<String>,
}

impl WebClassCredentials {
    pub fn cookie_str(&self) -> Option<&str> {
        self.session_cookie
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn api_token_str(&self) -> Option<&str> {
        self.api_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn has_password_credentials(&self) -> bool {
        let has_user = self
            .username
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let has_pass = self.password.as_deref().is_some_and(|s| !s.is_empty());
        has_user && has_pass
    }

    pub fn has_html_credentials(&self) -> bool {
        self.cookie_str().is_some() || self.has_password_credentials()
    }

    pub fn auth_mode(&self) -> &'static str {
        let c = self.cookie_str().is_some();
        let p = self.has_password_credentials();
        let a = self.api_token_str().is_some();
        match (c, p, a) {
            (true, true, true) => "cookie+password+api_token",
            (true, true, false) => "cookie+password",
            (true, false, true) => "cookie+api_token",
            (false, true, true) => "password+api_token",
            (true, false, false) => "cookie",
            (false, true, false) => "password",
            (false, false, true) => "api_token",
            (false, false, false) => "unconfigured",
        }
    }

    pub fn secret_values(&self) -> Vec<String> {
        let mut vals = Vec::new();
        for raw in [
            &self.session_cookie,
            &self.username,
            &self.password,
            &self.api_token,
        ]
        .into_iter()
        .flatten()
        {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                vals.push(trimmed.to_string());
            }
        }
        // Also redact individual cookie values parsed from session_cookie.
        if let Some(cookie) = self.cookie_str() {
            for part in cookie.split(';') {
                if let Some((_, v)) = part.split_once('=') {
                    let vt = v.trim();
                    if vt.len() >= 4 {
                        vals.push(vt.to_string());
                    }
                }
            }
        }
        vals
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebClassConfig {
    pub base_url: String,
    #[serde(default)]
    pub webclass_path: Option<String>,
}

impl WebClassConfig {
    pub fn normalized_base_url(&self) -> Result<String, WebClassError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .ok_or(WebClassError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        if trimmed.chars().any(char::is_whitespace)
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
        {
            return Err(WebClassError::InvalidConfig(
                "base_url must not contain credentials, query, fragment, or whitespace",
            ));
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(WebClassError::InvalidConfig("base_url host is empty"));
        }
        Ok(trimmed.to_string())
    }

    pub fn normalized_webclass_path(&self) -> Result<String, WebClassError> {
        let raw = self
            .webclass_path
            .as_deref()
            .map(|s| s.trim().trim_matches('/'))
            .unwrap_or("");
        if raw.is_empty() {
            return Ok(DEFAULT_WEBCLASS_PATH.to_string());
        }
        if raw.contains("://")
            || raw.contains("..")
            || raw.contains('?')
            || raw.contains('#')
            || raw.contains('@')
            || raw.contains('\\')
            || raw.contains("//")
            || raw.chars().any(char::is_whitespace)
        {
            return Err(WebClassError::InvalidConfig(
                "webclass_path must be a clean relative path without '..', scheme, query, fragment, or whitespace",
            ));
        }
        Ok(raw.to_string())
    }

    pub fn host(&self) -> Result<String, WebClassError> {
        let normalized = self.normalized_base_url()?;
        extract_host(&normalized).ok_or(WebClassError::InvalidConfig("base_url host is empty"))
    }

    pub fn origin(&self) -> Result<String, WebClassError> {
        let normalized = self.normalized_base_url()?;
        let rest = normalized
            .strip_prefix("https://")
            .ok_or(WebClassError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(WebClassError::InvalidConfig("base_url host is empty"));
        }
        Ok(format!("https://{authority}"))
    }

    pub fn root_url(&self) -> Result<String, WebClassError> {
        let origin = self.origin()?;
        let path = self.normalized_webclass_path()?;
        Ok(format!("{origin}/{path}"))
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SiteEntryConfig {
    #[serde(default)]
    pub alias: Option<String>,
    pub base_url: String,
    #[serde(default)]
    pub webclass_path: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebClassMultiConfig {
    #[serde(default)]
    pub default_site: Option<String>,
    #[serde(default)]
    pub site_label: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub webclass_path: Option<String>,
    #[serde(default)]
    pub site_2: Option<SiteEntryConfig>,
    #[serde(default)]
    pub site_3: Option<SiteEntryConfig>,
    #[serde(default)]
    pub site_4: Option<SiteEntryConfig>,
}

#[derive(Debug, Clone)]
pub struct ResolvedSite {
    pub slot: SiteSlot,
    pub alias: Option<String>,
    pub config: WebClassConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, WebClassError> {
        self.config.host()
    }

    pub fn identifier(&self) -> &str {
        self.alias
            .as_deref()
            .unwrap_or_else(|| self.slot.slot_name())
    }
}

fn clean_opt(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

impl WebClassMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, WebClassError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry = |slot: SiteSlot,
                              alias: Option<String>,
                              base_url: String,
                              webclass_path: Option<String>|
         -> Result<(), WebClassError> {
            let trimmed_url = base_url.trim();
            if trimmed_url.is_empty() {
                return Ok(());
            }
            let config = WebClassConfig {
                base_url: trimmed_url.to_string(),
                webclass_path: clean_opt(&webclass_path),
            };
            config.normalized_base_url()?;
            config.normalized_webclass_path()?;
            let clean_alias = clean_opt(&alias);
            if let Some(ref a) = clean_alias {
                let lower = a.to_ascii_lowercase();
                if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                    return Err(WebClassError::InvalidConfig(
                        "site alias must not collide with another slot name",
                    ));
                }
                if !seen_aliases.insert(lower) {
                    return Err(WebClassError::InvalidConfig(
                        "duplicate site alias across configured WebClass sites",
                    ));
                }
            }
            sites.push(ResolvedSite {
                slot,
                alias: clean_alias,
                config,
            });
            Ok(())
        };

        if let Some(ref base_url) = self.base_url {
            push_entry(
                SiteSlot::Primary,
                self.site_label.clone(),
                base_url.clone(),
                self.webclass_path.clone(),
            )?;
        }
        for (slot, entry_opt) in [
            (SiteSlot::Site2, &self.site_2),
            (SiteSlot::Site3, &self.site_3),
            (SiteSlot::Site4, &self.site_4),
        ] {
            if let Some(entry) = entry_opt {
                push_entry(
                    slot,
                    entry.alias.clone(),
                    entry.base_url.clone(),
                    entry.webclass_path.clone(),
                )?;
            }
        }

        if sites.is_empty() {
            return Err(WebClassError::NotConfigured(
                "at least one WebClass site base_url must be configured",
            ));
        }
        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, WebClassError> {
        let sites = self.configured_sites()?;
        let selector = requested
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.default_site
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });

        let Some(selector) = selector else {
            return Ok(sites[0].clone());
        };
        let lower = selector.to_ascii_lowercase();
        if let Some(found) = sites.iter().find(|s| {
            s.slot.matches_selector(&lower)
                || s.alias
                    .as_deref()
                    .is_some_and(|a| a.eq_ignore_ascii_case(&lower))
        }) {
            return Ok(found.clone());
        }

        let available: Vec<String> = sites
            .iter()
            .map(|s| match &s.alias {
                Some(a) => format!("{a} ({})", s.slot.slot_name()),
                None => s.slot.slot_name().to_string(),
            })
            .collect();
        Err(WebClassError::InvalidSite(format!(
            "unknown site; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, WebClassError> {
        Ok(self.resolve_site(None)?.identifier().to_string())
    }
}

// --- Pure-Rust URL, Encoding, Base64, Multipart, and CookieJar ---

pub fn percent_encode_into(input: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
}

pub fn encode_form(fields: &[(String, String)]) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in fields.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        percent_encode_into(k, &mut out);
        out.push('=');
        percent_encode_into(v, &mut out);
    }
    out
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    percent_encode_into(input, &mut out);
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, WebClassError> {
    let mut clean = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        clean.push(b);
    }
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if !clean.len().is_multiple_of(4) {
        return Err(WebClassError::InvalidInput(
            "filecontent_base64 length must be a multiple of 4".into(),
        ));
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.as_chunks::<4>().0 {
        let mut vals = [0u8; 4];
        let mut pads = 0usize;
        for (i, &b) in chunk.iter().enumerate() {
            if b == b'=' {
                if i < 2 {
                    return Err(WebClassError::InvalidInput("invalid base64 padding".into()));
                }
                pads += 1;
                vals[i] = 0;
            } else {
                if pads > 0 {
                    return Err(WebClassError::InvalidInput(
                        "invalid base64 data after padding".into(),
                    ));
                }
                vals[i] = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a' + 26,
                    b'0'..=b'9' => b - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => {
                        return Err(WebClassError::InvalidInput(
                            "invalid character in filecontent_base64".into(),
                        ));
                    }
                };
            }
        }
        if pads > 2 {
            return Err(WebClassError::InvalidInput(
                "too much base64 padding".into(),
            ));
        }
        let n = (u32::from(vals[0]) << 18)
            | (u32::from(vals[1]) << 12)
            | (u32::from(vals[2]) << 6)
            | u32::from(vals[3]);
        out.push((n >> 16) as u8);
        if pads < 2 {
            out.push((n >> 8) as u8);
        }
        if pads == 0 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

pub struct MultipartFile<'a> {
    pub field_name: &'a str,
    pub filename: &'a str,
    pub content_type: &'a str,
    pub data: &'a [u8],
}

fn sanitize_header_token(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '"' && c != '\\' && c != '/')
        .collect()
}

pub fn build_multipart_form(
    fields: &[(String, String)],
    file: Option<MultipartFile<'_>>,
) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    for (name, value) in fields {
        let safe_name = sanitize_header_token(name);
        body.extend_from_slice(format!("--{MULTIPART_BOUNDARY}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{safe_name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    if let Some(f) = file {
        let safe_field = sanitize_header_token(f.field_name);
        let safe_filename = sanitize_header_token(f.filename);
        let safe_ct: String = f
            .content_type
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        let ct = if safe_ct.trim().is_empty() {
            "application/octet-stream"
        } else {
            safe_ct.trim()
        };
        body.extend_from_slice(format!("--{MULTIPART_BOUNDARY}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{safe_field}\"; filename=\"{safe_filename}\"\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(format!("Content-Type: {ct}\r\n\r\n").as_bytes());
        body.extend_from_slice(f.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{MULTIPART_BOUNDARY}--\r\n").as_bytes());
    (
        format!("multipart/form-data; boundary={MULTIPART_BOUNDARY}"),
        body,
    )
}

#[derive(Debug, Clone, Default)]
pub struct CookieJar {
    /// Keyed strictly by `(host_lowercase, cookie_name)` to prevent cross-host leaks.
    entries: BTreeMap<(String, String), String>,
}

impl CookieJar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed_header_for_host(&mut self, host: &str, cookie_header: &str) {
        let host_l = host.to_ascii_lowercase();
        for pair in cookie_header.split(';') {
            let trimmed = pair.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((name, value)) = trimmed.split_once('=') {
                let n = name.trim();
                let v = value.trim();
                if !n.is_empty() {
                    self.entries
                        .insert((host_l.clone(), n.to_string()), v.to_string());
                }
            }
        }
    }

    pub fn absorb_set_cookies(&mut self, response_host: &str, headers: &[(String, String)]) {
        let host_l = response_host.to_ascii_lowercase();
        for (k, v) in headers {
            if !k.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            let mut parts = v.split(';');
            let Some(first) = parts.next() else {
                continue;
            };
            let Some((name_raw, val_raw)) = first.split_once('=') else {
                continue;
            };
            let name = name_raw.trim();
            let val = val_raw.trim();
            if name.is_empty() {
                continue;
            }
            let mut delete = val.is_empty();
            let mut domain_mismatch = false;
            for attr in parts {
                let a = attr.trim();
                if let Some((ak, av)) = a.split_once('=') {
                    if ak.trim().eq_ignore_ascii_case("max-age") {
                        if let Ok(secs) = av.trim().parse::<i64>()
                            && secs <= 0
                        {
                            delete = true;
                        }
                    } else if ak.trim().eq_ignore_ascii_case("domain") {
                        let d = av.trim().trim_start_matches('.').to_ascii_lowercase();
                        if !d.is_empty() && d != host_l {
                            // Never accept cookies scoped to another host.
                            domain_mismatch = true;
                        }
                    }
                }
            }
            if domain_mismatch {
                continue;
            }
            let key = (host_l.clone(), name.to_string());
            if delete {
                self.entries.remove(&key);
            } else {
                self.entries.insert(key, val.to_string());
            }
        }
    }

    pub fn cookie_header_for_host(&self, host: &str) -> Option<String> {
        let host_l = host.to_ascii_lowercase();
        let pairs: Vec<String> = self
            .entries
            .iter()
            .filter(|((h, _), _)| h == &host_l)
            .map(|((_, name), val)| format!("{name}={val}"))
            .collect();
        if pairs.is_empty() {
            None
        } else {
            Some(pairs.join("; "))
        }
    }

    pub fn secret_values(&self) -> Vec<String> {
        self.entries
            .values()
            .filter(|v| v.len() >= 4)
            .cloned()
            .collect()
    }
}

pub fn extract_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(ipv6) = host_port.strip_prefix('[') {
        ipv6.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

pub fn is_same_host_https(base_host: &str, url: &str) -> bool {
    if url.chars().any(char::is_whitespace) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    extract_host(url).is_some_and(|h| h.eq_ignore_ascii_case(base_host))
}

fn normalize_path(path: &str) -> String {
    let mut stack = Vec::new();
    let trailing_slash = path.ends_with('/');
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            s => stack.push(s),
        }
    }
    let mut out = format!("/{}", stack.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    out
}

pub fn resolve_url(current_url: &str, href: &str) -> Result<String, WebClassError> {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return Ok(current_url.to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("mailto:")
        || lower.starts_with("http://")
    {
        return Err(WebClassError::InvalidInput(
            "only https:// or relative URLs are permitted".into(),
        ));
    }
    if lower.starts_with("https://") {
        return Ok(trimmed.to_string());
    }
    let rest = current_url
        .strip_prefix("https://")
        .ok_or(WebClassError::InvalidInput(
            "current URL must use https://".into(),
        ))?;
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if let Some(proto_rel) = trimmed.strip_prefix("//") {
        return Ok(format!("https://{proto_rel}"));
    }
    let (cur_path, _cur_query) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));
    let cur_path = cur_path.split('#').next().unwrap_or(cur_path);

    if trimmed.starts_with('/') {
        let (p, q) = trimmed.split_once('?').unwrap_or((trimmed, ""));
        let p = p.split('#').next().unwrap_or(p);
        let q = q.split('#').next().unwrap_or(q);
        let norm = normalize_path(p);
        return if q.is_empty() {
            Ok(format!("https://{authority}{norm}"))
        } else {
            Ok(format!("https://{authority}{norm}?{q}"))
        };
    }
    if trimmed.starts_with('?') {
        let q = trimmed.split('#').next().unwrap_or(trimmed);
        return Ok(format!("https://{authority}{cur_path}{q}"));
    }
    let base_dir = match cur_path.rfind('/') {
        Some(idx) => &cur_path[..=idx],
        None => "/",
    };
    let combined = format!("{base_dir}{trimmed}");
    let (p, q) = combined.split_once('?').unwrap_or((&combined, ""));
    let p = p.split('#').next().unwrap_or(p);
    let q = q.split('#').next().unwrap_or(q);
    let norm = normalize_path(p);
    if q.is_empty() {
        Ok(format!("https://{authority}{norm}"))
    } else {
        Ok(format!("https://{authority}{norm}?{q}"))
    }
}

pub fn append_acs_token(url: &str, acs_token: Option<&str>) -> String {
    let Some(tok) = acs_token.map(str::trim).filter(|s| !s.is_empty()) else {
        return url.to_string();
    };
    if url.contains("acs_=") {
        return url.to_string();
    }
    let (base, frag) = url.split_once('#').unwrap_or((url, ""));
    let sep = if base.contains('?') { '&' } else { '?' };
    if frag.is_empty() {
        format!("{base}{sep}acs_={}", percent_encode(tok))
    } else {
        format!("{base}{sep}acs_={}#{frag}", percent_encode(tok))
    }
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn is_login_or_idp_location(location: &str) -> bool {
    let l = location.to_ascii_lowercase();
    l.contains("login.php")
        || l.contains("/login")
        || l.contains("/idp/")
        || l.contains("/cas/")
        || l.contains("shibboleth")
        || l.contains("simplesaml")
        || l.contains("/adfs/")
        || l.contains("/saml")
        || l.contains("/sso/")
}

// --- Session & Auth Client ---

#[derive(Debug, Clone)]
pub struct FetchedPage {
    pub url: String,
    pub status: u16,
    pub html: String,
    pub frames_followed: Vec<String>,
}

pub struct WebClassSession {
    pub base_host: String,
    pub root_url: String,
    pub api_token: Option<String>,
    creds: WebClassCredentials,
    cookies: RefCell<CookieJar>,
    acs_token: RefCell<Option<String>>,
}

impl WebClassSession {
    pub fn new(
        config: &WebClassConfig,
        creds: &WebClassCredentials,
    ) -> Result<Self, WebClassError> {
        let base_host = config.host()?;
        let root_url = config.root_url()?;
        let mut jar = CookieJar::new();
        if let Some(cookie) = creds.cookie_str() {
            jar.seed_header_for_host(&base_host, cookie);
        }
        Ok(Self {
            base_host,
            root_url,
            api_token: creds.api_token_str().map(str::to_string),
            creds: creds.clone(),
            cookies: RefCell::new(jar),
            acs_token: RefCell::new(None),
        })
    }

    pub fn acs_token(&self) -> Option<String> {
        self.acs_token.borrow().clone()
    }

    pub fn set_acs_token(&self, tok: String) {
        let t = tok.trim();
        if !t.is_empty() {
            *self.acs_token.borrow_mut() = Some(t.to_string());
        }
    }

    pub fn cookie_header(&self) -> Option<String> {
        self.cookies
            .borrow()
            .cookie_header_for_host(&self.base_host)
    }

    pub fn has_password_credentials(&self) -> bool {
        self.creds.has_password_credentials()
    }

    pub fn has_html_credentials(&self) -> bool {
        self.cookie_header().is_some() || self.creds.has_password_credentials()
    }

    pub fn static_cookie_marker(&self) -> Option<String> {
        self.creds.cookie_str().map(str::to_string)
    }

    pub fn validate_same_host_url(&self, raw_url: &str) -> Result<String, WebClassError> {
        let resolved = resolve_url(&format!("{}/", self.root_url), raw_url)?;
        if !is_same_host_https(&self.base_host, &resolved) {
            return Err(WebClassError::CrossHostRedirect);
        }
        Ok(resolved)
    }

    pub fn root_endpoint(&self, rel: &str) -> String {
        let trimmed = rel.trim_start_matches('/');
        format!("{}/{}", self.root_url, trimmed)
    }

    pub fn course_url(&self, course_id: &str) -> String {
        format!(
            "{}/course.php/{}/",
            self.root_url,
            percent_encode(course_id)
        )
    }

    pub fn rest_url(&self, path: &str) -> String {
        let trimmed = path.trim_start_matches('/');
        format!("{}/api.php/rest/{trimmed}", self.root_url)
    }

    fn redaction_list(&self) -> Vec<String> {
        let mut secrets = self.creds.secret_values();
        secrets.extend(self.cookies.borrow().secret_values());
        secrets
    }

    fn redact(&self, msg: &str) -> String {
        let owned = self.redaction_list();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        redact_secrets(msg, &refs)
    }

    fn build_headers(
        &self,
        url: &str,
        extra: &[(&str, String)],
    ) -> Result<Vec<(String, String)>, WebClassError> {
        if !is_same_host_https(&self.base_host, url) {
            return Err(WebClassError::CrossHostRedirect);
        }
        let mut headers = Vec::new();
        if let Some(cookie) = self
            .cookies
            .borrow()
            .cookie_header_for_host(&self.base_host)
        {
            headers.push(("cookie".to_string(), cookie));
        }
        for (k, v) in extra {
            headers.push(((*k).to_string(), v.clone()));
        }
        Ok(headers)
    }

    fn send_with_redirects(
        &self,
        http: &dyn HttpClient,
        initial_method: &str,
        initial_url: &str,
        extra_headers: &[(&str, String)],
        initial_body: Option<&[u8]>,
        opts: RedirectOpts,
    ) -> Result<(String, HttpResp), WebClassError> {
        let RedirectOpts {
            pre_dispatch,
            detect_login_redirect,
        } = opts;
        let mut method = initial_method.to_ascii_uppercase();
        let mut url = initial_url.to_string();
        let mut body_owned = initial_body.map(<[u8]>::to_vec);
        let mut cur_extra = extra_headers.to_vec();

        for hop in 0..=MAX_REDIRECTS {
            if !is_same_host_https(&self.base_host, &url) {
                return Err(WebClassError::CrossHostRedirect);
            }
            if let Some(tok) = extract_acs_token_from_url(&url) {
                self.set_acs_token(tok);
            }
            let req_headers = self.build_headers(&url, &cur_extra)?;
            let resp = http
                .request(&method, &url, &req_headers, body_owned.as_deref())
                .map_err(|e| WebClassError::Transport(self.redact(&e)))?;

            self.cookies
                .borrow_mut()
                .absorb_set_cookies(&self.base_host, &resp.headers);

            if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
                let Some(location) = find_header(&resp.headers, "location") else {
                    return Ok((url, resp));
                };
                if let Some(tok) = extract_acs_token_from_url(location) {
                    self.set_acs_token(tok);
                }
                if detect_login_redirect && is_login_or_idp_location(location) {
                    return Err(WebClassError::SessionExpired { pre_dispatch });
                }
                let next_url = resolve_url(&url, location)?;
                if !is_same_host_https(&self.base_host, &next_url) {
                    if detect_login_redirect {
                        return Err(WebClassError::SessionExpired { pre_dispatch });
                    }
                    return Err(WebClassError::CrossHostRedirect);
                }
                if hop == MAX_REDIRECTS {
                    return Err(WebClassError::TooManyRedirects);
                }
                if matches!(resp.status, 301..=303) {
                    method = "GET".to_string();
                    body_owned = None;
                    cur_extra.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
                } else if !pre_dispatch {
                    // Never automatically replay a non-idempotent POST across 307/308.
                    return Err(WebClassError::Http(resp.status));
                }
                url = next_url;
                continue;
            }

            if resp.body.len() > MAX_RESPONSE_BYTES {
                return Err(WebClassError::Decode);
            }
            return Ok((url, resp));
        }
        Err(WebClassError::TooManyRedirects)
    }

    pub fn login_with_password(&self, http: &dyn HttpClient) -> Result<String, WebClassError> {
        let username = self
            .creds
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let password = self.creds.password.as_deref().filter(|s| !s.is_empty());
        let (Some(username), Some(password)) = (username, password) else {
            return Err(WebClassError::NotConfigured(
                "secret 'webclass_session_cookie' (or both username and password for this site) is required",
            ));
        };

        let login_url = self.root_endpoint("login.php");
        let (form_page_url, get_resp) = self.send_with_redirects(
            http,
            "GET",
            &login_url,
            &[],
            None,
            RedirectOpts::PRE_DISPATCH,
        )?;
        if !(200..300).contains(&get_resp.status) {
            return Err(if matches!(get_resp.status, 401 | 403) {
                WebClassError::AuthFailed
            } else {
                WebClassError::Http(get_resp.status)
            });
        }
        let get_html = String::from_utf8_lossy(&get_resp.body).into_owned();
        if let Some(tok) = extract_acs_token(&get_html) {
            self.set_acs_token(tok);
        }

        let forms = extract_forms(&get_html);
        let login_form = forms
            .iter()
            .find(|f| f.find_password_input_name().is_some())
            .or_else(|| forms.first());

        let mut fields = Vec::new();
        let post_url = if let Some(form) = login_form {
            fields.extend(form.hidden_fields());
            let user_field = form
                .find_field_name(&["username", "user", "id", "uid", "login_id"])
                .unwrap_or_else(|| "username".to_string());
            let pass_field = form
                .find_password_input_name()
                .unwrap_or_else(|| "password".to_string());
            fields.push((user_field, username.to_string()));
            fields.push((pass_field, password.to_string()));
            if let Some((btn_name, btn_val)) = form
                .find_submit_matching(&["login", "ログイン", "signin"])
                .or_else(|| form.first_named_submit())
            {
                fields.push((btn_name, btn_val));
            } else {
                fields.push(("login".to_string(), "ログイン".to_string()));
            }
            if form.action.trim().is_empty() {
                form_page_url.clone()
            } else {
                resolve_url(&form_page_url, &form.action)?
            }
        } else {
            if let Some(tok) = self.acs_token() {
                fields.push(("acs_".to_string(), tok));
            }
            fields.push(("username".to_string(), username.to_string()));
            fields.push(("password".to_string(), password.to_string()));
            fields.push(("login".to_string(), "ログイン".to_string()));
            login_url.clone()
        };

        if !is_same_host_https(&self.base_host, &post_url) {
            return Err(WebClassError::CrossHostRedirect);
        }
        let encoded = encode_form(&fields);
        let extra = [(
            "content-type",
            "application/x-www-form-urlencoded".to_string(),
        )];
        let (final_url, post_resp) = self.send_with_redirects(
            http,
            "POST",
            &post_url,
            &extra,
            Some(encoded.as_bytes()),
            RedirectOpts::PRE_DISPATCH,
        )?;
        if !(200..300).contains(&post_resp.status) {
            return Err(if matches!(post_resp.status, 401 | 403) {
                WebClassError::AuthFailed
            } else {
                WebClassError::Http(post_resp.status)
            });
        }
        let post_html = String::from_utf8_lossy(&post_resp.body).into_owned();
        if let Some(tok) = extract_acs_token(&post_html) {
            self.set_acs_token(tok);
        }
        if looks_like_login_html(&post_html)
            || final_url.to_ascii_lowercase().contains("login.php")
                && post_html.contains("password")
        {
            return Err(WebClassError::AuthFailed);
        }
        Ok(self
            .cookie_header()
            .or_else(|| self.acs_token())
            .unwrap_or_else(|| "__authenticated__".to_string()))
    }

    pub fn get_page(
        &self,
        http: &dyn HttpClient,
        raw_url: &str,
        follow_frames: bool,
    ) -> Result<FetchedPage, WebClassError> {
        let with_acs = append_acs_token(raw_url, self.acs_token().as_deref());
        let target = self.validate_same_host_url(&with_acs)?;
        self.get_page_depth(http, &target, follow_frames, 0, Vec::new())
    }

    fn get_page_depth(
        &self,
        http: &dyn HttpClient,
        url: &str,
        follow_frames: bool,
        depth: usize,
        mut frames_followed: Vec<String>,
    ) -> Result<FetchedPage, WebClassError> {
        let (final_url, resp) = self.send_with_redirects(
            http,
            "GET",
            url,
            &[],
            None,
            RedirectOpts::PRE_DISPATCH_DETECT_LOGIN,
        )?;
        if matches!(resp.status, 401 | 403) {
            return Err(WebClassError::SessionExpired { pre_dispatch: true });
        }
        if !(200..300).contains(&resp.status) {
            return Err(WebClassError::Http(resp.status));
        }
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        if let Some(tok) = extract_acs_token(&html) {
            self.set_acs_token(tok);
        }
        if looks_like_login_html(&html) {
            return Err(WebClassError::SessionExpired { pre_dispatch: true });
        }

        if follow_frames && depth < MAX_FRAME_DEPTH {
            let raw_frames = extract_frames(&html);
            let preferred = select_content_frame(&raw_frames);
            if let Some(frame_src) = preferred
                && let Ok(resolved) = resolve_url(&final_url, &frame_src)
                && is_same_host_https(&self.base_host, &resolved)
                && !frames_followed.contains(&resolved)
                && frames_followed.len() < MAX_FRAMES_PER_PAGE
            {
                let with_acs = append_acs_token(&resolved, self.acs_token().as_deref());
                frames_followed.push(with_acs.clone());
                let inner = self.get_page_depth(
                    http,
                    &with_acs,
                    follow_frames,
                    depth + 1,
                    frames_followed,
                )?;
                return Ok(inner);
            }
        }

        Ok(FetchedPage {
            url: final_url,
            status: resp.status,
            html,
            frames_followed,
        })
    }

    pub fn post_form_final(
        &self,
        http: &dyn HttpClient,
        raw_url: &str,
        fields: &[(String, String)],
    ) -> Result<FetchedPage, WebClassError> {
        let with_acs = append_acs_token(raw_url, self.acs_token().as_deref());
        let target = self.validate_same_host_url(&with_acs)?;
        let encoded = encode_form(fields);
        let extra = [(
            "content-type",
            "application/x-www-form-urlencoded".to_string(),
        )];
        let (final_url, resp) = self.send_with_redirects(
            http,
            "POST",
            &target,
            &extra,
            Some(encoded.as_bytes()),
            RedirectOpts::FINAL_POST,
        )?;
        self.finish_post_response(final_url, resp)
    }

    pub fn post_multipart_final(
        &self,
        http: &dyn HttpClient,
        raw_url: &str,
        fields: &[(String, String)],
        file: Option<MultipartFile<'_>>,
    ) -> Result<FetchedPage, WebClassError> {
        let with_acs = append_acs_token(raw_url, self.acs_token().as_deref());
        let target = self.validate_same_host_url(&with_acs)?;
        let (content_type, payload) = build_multipart_form(fields, file);
        let extra = [("content-type", content_type)];
        let (final_url, resp) = self.send_with_redirects(
            http,
            "POST",
            &target,
            &extra,
            Some(&payload),
            RedirectOpts::FINAL_POST,
        )?;
        self.finish_post_response(final_url, resp)
    }

    fn finish_post_response(
        &self,
        final_url: String,
        resp: HttpResp,
    ) -> Result<FetchedPage, WebClassError> {
        // Security invariant: final write POST errors are NEVER marked pre_dispatch=true
        // so write tools can never double-submit.
        if matches!(resp.status, 401 | 403) {
            return Err(WebClassError::SessionExpired {
                pre_dispatch: false,
            });
        }
        if !(200..300).contains(&resp.status) {
            return Err(WebClassError::Http(resp.status));
        }
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        if let Some(tok) = extract_acs_token(&html) {
            self.set_acs_token(tok);
        }
        if looks_like_login_html(&html) {
            return Err(WebClassError::SessionExpired {
                pre_dispatch: false,
            });
        }
        Ok(FetchedPage {
            url: final_url,
            status: resp.status,
            html,
            frames_followed: Vec::new(),
        })
    }

    pub fn api_get_json(
        &self,
        http: &dyn HttpClient,
        rest_path: &str,
    ) -> Result<Value, WebClassError> {
        let token = self
            .api_token
            .as_deref()
            .ok_or(WebClassError::NotConfigured(
                "secret 'webclass_api_token' is required for WebClass REST API calls",
            ))?;
        let url = self.rest_url(rest_path);
        let extra = [
            ("authorization", format!("Bearer {token}")),
            ("accept", "application/json".to_string()),
        ];
        let (_final_url, resp) =
            self.send_with_redirects(http, "GET", &url, &extra, None, RedirectOpts::PRE_DISPATCH)?;
        if matches!(resp.status, 401 | 403) {
            return Err(WebClassError::SessionExpired { pre_dispatch: true });
        }
        if !(200..300).contains(&resp.status) {
            return Err(WebClassError::Http(resp.status));
        }
        serde_json::from_slice::<Value>(&resp.body).map_err(|_| WebClassError::Decode)
    }
}

#[derive(Debug, Clone, Copy)]
struct RedirectOpts {
    pre_dispatch: bool,
    detect_login_redirect: bool,
}

impl RedirectOpts {
    const PRE_DISPATCH: Self = Self {
        pre_dispatch: true,
        detect_login_redirect: false,
    };
    const PRE_DISPATCH_DETECT_LOGIN: Self = Self {
        pre_dispatch: true,
        detect_login_redirect: true,
    };
    const FINAL_POST: Self = Self {
        pre_dispatch: false,
        detect_login_redirect: true,
    };
}

fn select_content_frame(frames: &[String]) -> Option<String> {
    if frames.is_empty() {
        return None;
    }
    let preferred_keywords = [
        "txtbk_show",
        "qstn_contents",
        "do_question",
        "answer",
        "report",
        "show_info",
        "content",
        "main",
    ];
    for kw in preferred_keywords {
        if let Some(found) = frames.iter().find(|f| f.to_ascii_lowercase().contains(kw)) {
            return Some(found.clone());
        }
    }
    let skip_keywords = ["head", "menu", "navi", "title", "footer", "header", "bar"];
    frames
        .iter()
        .find(|f| {
            let l = f.to_ascii_lowercase();
            !skip_keywords.iter().any(|sk| l.contains(sk))
        })
        .cloned()
        .or_else(|| frames.last().cloned())
}
