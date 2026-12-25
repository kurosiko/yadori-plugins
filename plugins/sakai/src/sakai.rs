use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, redact_secrets};

pub const SESSION_LOGIN_ENDPOINT: &str = "/direct/session";
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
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
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResp, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SakaiError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    InvalidInput(String),
    NotConfigured(&'static str),
    Http(u16),
    Auth,
    Transport(String),
    Decode,
}

impl SakaiError {
    pub fn auth_failure_kind(&self) -> AuthFailureKind {
        match self {
            Self::Http(401 | 403) | Self::Auth => AuthFailureKind::PreDispatchTokenRejected,
            _ => AuthFailureKind::NotAuth,
        }
    }
}

impl fmt::Display for SakaiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include response bodies, URLs, or credential values.
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid Sakai configuration: {msg}"),
            Self::InvalidSite(msg) => write!(f, "invalid Sakai site selection: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid Sakai request input: {msg}"),
            Self::NotConfigured(msg) => write!(f, "Sakai plugin not configured: {msg}"),
            Self::Http(status) => write!(f, "Sakai returned HTTP {status}"),
            Self::Auth => f.write_str("Sakai authentication failed"),
            Self::Transport(msg) => write!(f, "Sakai transport failed: {msg}"),
            Self::Decode => f.write_str("invalid Sakai response"),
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

    pub const fn secret_keys(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Primary => ("sakai_session_cookie", "sakai_username", "sakai_password"),
            Self::Site2 => (
                "site_2_sakai_session_cookie",
                "site_2_sakai_username",
                "site_2_sakai_password",
            ),
            Self::Site3 => (
                "site_3_sakai_session_cookie",
                "site_3_sakai_username",
                "site_3_sakai_password",
            ),
            Self::Site4 => (
                "site_4_sakai_session_cookie",
                "site_4_sakai_username",
                "site_4_sakai_password",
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
pub struct SakaiCredentials {
    pub session_cookie: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl SakaiCredentials {
    pub fn raw_session_cookie(&self) -> Option<&str> {
        self.session_cookie
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn normalized_cookie_header(&self) -> Result<Option<String>, SakaiError> {
        let Some(raw) = self.raw_session_cookie() else {
            return Ok(None);
        };
        let jar = CookieJar::from_cookie_header(raw)?;
        if jar.is_empty() {
            Ok(None)
        } else {
            Ok(Some(jar.to_header_value()))
        }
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

    pub fn auth_mode(&self) -> &'static str {
        match (
            self.raw_session_cookie().is_some(),
            self.has_password_credentials(),
        ) {
            (true, true) => "cookie+password",
            (true, false) => "cookie",
            (false, true) => "password",
            (false, false) => "unconfigured",
        }
    }

    pub fn secret_values(&self, active_cookie: Option<&str>) -> Vec<String> {
        let mut secrets = Vec::new();
        let mut push = |val: &str| {
            if !val.is_empty() && !secrets.iter().any(|s| s == val) {
                secrets.push(val.to_string());
            }
        };
        if let Some(raw) = self.raw_session_cookie() {
            push(raw);
            if let Ok(jar) = CookieJar::from_cookie_header(raw) {
                let hdr = jar.to_header_value();
                push(&hdr);
                for v in jar.values() {
                    push(v);
                }
            }
        }
        if let Some(user) = self.username.as_deref().map(str::trim) {
            push(user);
        }
        if let Some(pass) = self.password.as_deref() {
            push(pass);
        }
        if let Some(active) = active_cookie.map(str::trim).filter(|s| !s.is_empty()) {
            push(active);
            if let Ok(jar) = CookieJar::from_cookie_header(active) {
                for v in jar.values() {
                    push(v);
                }
            }
        }
        secrets
    }

    pub fn redact(&self, message: &str, active_cookie: Option<&str>) -> String {
        let owned = self.secret_values(active_cookie);
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        redact_secrets(message, &refs)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SakaiConfig {
    pub base_url: String,
}

impl SakaiConfig {
    pub fn normalized_base_url(&self) -> Result<String, SakaiError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .ok_or(SakaiError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        if trimmed.chars().any(char::is_whitespace)
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
        {
            return Err(SakaiError::InvalidConfig(
                "base_url must not contain credentials, query, fragment, or whitespace",
            ));
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(SakaiError::InvalidConfig("base_url host is empty"));
        }
        Ok(trimmed.to_string())
    }

    pub fn host(&self) -> Result<String, SakaiError> {
        let normalized = self.normalized_base_url()?;
        let rest = normalized
            .strip_prefix("https://")
            .ok_or(SakaiError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        let host = if let Some(ipv6) = authority.strip_prefix('[') {
            ipv6.split(']').next().unwrap_or(authority)
        } else {
            authority.split(':').next().unwrap_or(authority)
        };
        if host.is_empty() {
            return Err(SakaiError::InvalidConfig("base_url host is empty"));
        }
        Ok(host.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SiteEntryConfig {
    #[serde(default)]
    pub alias: Option<String>,
    pub base_url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SakaiMultiConfig {
    #[serde(default)]
    pub default_site: Option<String>,
    #[serde(default)]
    pub site_label: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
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
    pub config: SakaiConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, SakaiError> {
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

impl SakaiMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, SakaiError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry =
            |slot: SiteSlot, alias: Option<String>, base_url: String| -> Result<(), SakaiError> {
                let trimmed_url = base_url.trim();
                if trimmed_url.is_empty() {
                    return Ok(());
                }
                let config = SakaiConfig {
                    base_url: trimmed_url.to_string(),
                };
                config.normalized_base_url()?;
                let clean_alias = clean_opt(&alias);
                if let Some(ref a) = clean_alias {
                    let lower = a.to_ascii_lowercase();
                    if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                        return Err(SakaiError::InvalidConfig(
                            "site alias must not collide with another slot name",
                        ));
                    }
                    if !seen_aliases.insert(lower) {
                        return Err(SakaiError::InvalidConfig(
                            "duplicate site alias across configured Sakai sites",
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
            push_entry(SiteSlot::Primary, self.site_label.clone(), base_url.clone())?;
        }
        for (slot, entry_opt) in [
            (SiteSlot::Site2, &self.site_2),
            (SiteSlot::Site3, &self.site_3),
            (SiteSlot::Site4, &self.site_4),
        ] {
            if let Some(entry) = entry_opt {
                push_entry(slot, entry.alias.clone(), entry.base_url.clone())?;
            }
        }

        if sites.is_empty() {
            return Err(SakaiError::NotConfigured(
                "at least one Sakai site base_url must be configured",
            ));
        }
        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, SakaiError> {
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
        Err(SakaiError::InvalidSite(format!(
            "unknown site; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, SakaiError> {
        Ok(self.resolve_site(None)?.identifier().to_string())
    }
}

// --- Pure-Rust URL, Form, Base64, Multipart, and Cookie utilities ---

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    percent_encode_into(input, &mut out);
    out
}

pub fn encode_path_segment(segment: &str) -> String {
    percent_encode(segment)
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

pub fn build_query(params: &[(String, String)]) -> String {
    if params.is_empty() {
        return String::new();
    }
    format!("?{}", encode_form(params))
}

fn percent_encode_into(input: &str, out: &mut String) {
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

pub fn decode_base64(input: &str) -> Result<Vec<u8>, SakaiError> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(SakaiError::InvalidInput("invalid base64 length".into()));
    }

    let val = |b: u8| -> Result<u8, SakaiError> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' | b'-' => Ok(62),
            b'/' | b'_' => Ok(63),
            _ => Err(SakaiError::InvalidInput("invalid base64 character".into())),
        }
    };

    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for (chunk_idx, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let is_last = chunk_idx + 1 == bytes.len() / 4;
        if chunk[0] == b'=' || chunk[1] == b'=' {
            return Err(SakaiError::InvalidInput("invalid base64 padding".into()));
        }
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if (pad2 && !pad3) || ((pad2 || pad3) && !is_last) {
            return Err(SakaiError::InvalidInput("invalid base64 padding".into()));
        }
        let c = if pad2 { 0 } else { val(chunk[2])? };
        let d = if pad3 { 0 } else { val(chunk[3])? };

        out.push((a << 2) | (b >> 4));
        if !pad2 {
            out.push((b << 4) | (c >> 2));
        }
        if !pad3 {
            out.push((c << 6) | d);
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
        .filter(|&c| c != '\r' && c != '\n' && c != '"' && c != '\0')
        .collect()
}

fn contains_subsequence(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

pub fn build_multipart_form_data(
    fields: &[(&str, &str)],
    file: Option<MultipartFile<'_>>,
) -> (String, Vec<u8>) {
    let mut boundary = "----YadoriSakaiBoundary7MA4YWxkTrZu0gW".to_string();
    let mut suffix: u32 = 0;
    loop {
        let collides_field = fields
            .iter()
            .any(|(k, v)| k.contains(&boundary) || v.contains(&boundary));
        let collides_file = file
            .as_ref()
            .is_some_and(|f| contains_subsequence(f.data, boundary.as_bytes()));
        if !collides_field && !collides_file {
            break;
        }
        suffix += 1;
        boundary = format!("----YadoriSakaiBoundary7MA4YWxkTrZu0gW{suffix}");
    }

    let mut body = Vec::new();
    for (name, value) in fields {
        let safe_name = sanitize_header_token(name);
        body.extend_from_slice(b"--");
        body.extend_from_slice(boundary.as_bytes());
        body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        body.extend_from_slice(safe_name.as_bytes());
        body.extend_from_slice(b"\"\r\n\r\n");
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }

    if let Some(f) = file {
        let safe_field = sanitize_header_token(f.field_name);
        let safe_filename = sanitize_header_token(f.filename);
        let safe_ct = {
            let s = sanitize_header_token(f.content_type);
            if s.trim().is_empty() {
                "application/octet-stream".to_string()
            } else {
                s
            }
        };
        body.extend_from_slice(b"--");
        body.extend_from_slice(boundary.as_bytes());
        body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        body.extend_from_slice(safe_field.as_bytes());
        body.extend_from_slice(b"\"; filename=\"");
        body.extend_from_slice(safe_filename.as_bytes());
        body.extend_from_slice(b"\"\r\nContent-Type: ");
        body.extend_from_slice(safe_ct.as_bytes());
        body.extend_from_slice(b"\r\n\r\n");
        body.extend_from_slice(f.data);
        body.extend_from_slice(b"\r\n");
    }

    body.extend_from_slice(b"--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"--\r\n");

    (format!("multipart/form-data; boundary={boundary}"), body)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CookieJar {
    cookies: BTreeMap<String, String>,
}

fn has_ctl(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7F)
}

impl CookieJar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_cookie_header(raw: &str) -> Result<Self, SakaiError> {
        let trimmed = raw.trim();
        let stripped = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("cookie:") {
            trimmed[7..].trim()
        } else {
            trimmed
        };
        if has_ctl(stripped) {
            return Err(SakaiError::InvalidConfig(
                "session cookie must not contain control characters",
            ));
        }
        let mut jar = Self::new();
        if stripped.is_empty() {
            return Ok(jar);
        }
        if !stripped.contains('=') {
            jar.set("JSESSIONID", stripped);
            return Ok(jar);
        }
        for pair in stripped.split(';') {
            let item = pair.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((k, v)) = item.split_once('=') {
                let name = k.trim();
                let value = v.trim();
                if !name.is_empty() && !value.is_empty() {
                    jar.set(name, value);
                }
            }
        }
        Ok(jar)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        let k = name.trim();
        let v = value.trim();
        if !k.is_empty() && !has_ctl(k) && !has_ctl(v) {
            self.cookies.insert(k.to_string(), v.to_string());
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.cookies.get(name).map(String::as_str)
    }

    pub fn has_jsessionid(&self) -> bool {
        self.cookies
            .keys()
            .any(|k| k.eq_ignore_ascii_case("JSESSIONID"))
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn values(&self) -> impl Iterator<Item = &str> {
        self.cookies.values().map(String::as_str)
    }

    pub fn apply_set_cookie(&mut self, header_value: &str) {
        if has_ctl(header_value) {
            return;
        }
        let mut parts = header_value.split(';');
        let Some(first) = parts.next() else {
            return;
        };
        let Some((name, val)) = first.split_once('=') else {
            return;
        };
        let name = name.trim();
        let val = val.trim();
        if name.is_empty() {
            return;
        }
        let mut delete = val.is_empty();
        for attr in parts {
            let attr = attr.trim();
            if let Some((ak, av)) = attr.split_once('=')
                && ak.trim().eq_ignore_ascii_case("max-age")
                && av.trim().parse::<i64>().is_ok_and(|n| n <= 0)
            {
                delete = true;
            }
        }
        if delete {
            self.cookies.remove(name);
        } else {
            self.cookies.insert(name.to_string(), val.to_string());
        }
    }

    pub fn apply_response_headers(&mut self, headers: &[(String, String)]) {
        for (name, value) in headers {
            if name.eq_ignore_ascii_case("set-cookie") {
                self.apply_set_cookie(value);
            }
        }
    }

    pub fn to_header_value(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

// --- Sakai HTTP & auth operations ---

pub fn login_session(
    config: &SakaiConfig,
    creds: &SakaiCredentials,
    http: &dyn HttpClient,
) -> Result<String, SakaiError> {
    let username = creds
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let password = creds.password.as_deref().filter(|s| !s.is_empty());
    let (Some(username), Some(password)) = (username, password) else {
        return Err(SakaiError::NotConfigured(
            "secret 'sakai_session_cookie' (or both username and password for this site) is required",
        ));
    };

    let base = config.normalized_base_url()?;
    let url = format!("{base}{SESSION_LOGIN_ENDPOINT}");
    let form = encode_form(&[
        ("_username".to_string(), username.to_string()),
        ("_password".to_string(), password.to_string()),
    ]);
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "text/plain, application/json"),
    ];
    let resp = http
        .request("POST", &url, &headers, Some(form.as_bytes()))
        .map_err(|e| SakaiError::Transport(creds.redact(&e, None)))?;

    if matches!(resp.status, 401 | 403) {
        return Err(SakaiError::Http(resp.status));
    }
    if !(200..300).contains(&resp.status) {
        return Err(SakaiError::Http(resp.status));
    }
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(SakaiError::Decode);
    }

    let mut jar = CookieJar::new();
    jar.apply_response_headers(&resp.headers);

    if !jar.has_jsessionid() {
        let text = std::str::from_utf8(&resp.body).map_err(|_| SakaiError::Decode)?;
        let trimmed = text.trim();
        let is_plain_session_id = !trimmed.is_empty()
            && !has_ctl(trimmed)
            && !trimmed.chars().any(char::is_whitespace)
            && !trimmed.contains('<')
            && !trimmed.contains('>')
            && !trimmed.contains('{')
            && !trimmed.contains('}')
            && !trimmed.contains(';');
        if is_plain_session_id {
            jar.set("JSESSIONID", trimmed);
        }
    }

    if jar.is_empty() {
        return Err(SakaiError::Auth);
    }
    Ok(jar.to_header_value())
}

fn looks_like_html(text: &str) -> bool {
    let head: String = text.trim_start().chars().take(16).collect();
    let lower = head.to_ascii_lowercase();
    lower.starts_with("<!doctype html") || lower.starts_with("<html")
}

#[allow(clippy::too_many_arguments)]
pub fn request_json(
    config: &SakaiConfig,
    creds: &SakaiCredentials,
    cookie_header: &str,
    method: &str,
    path: &str,
    query: &[(String, String)],
    content_type: Option<&str>,
    body: Option<&[u8]>,
    http: &dyn HttpClient,
) -> Result<Value, SakaiError> {
    let base = config.normalized_base_url()?;
    let url = format!("{base}{path}{}", build_query(query));
    let mut headers: Vec<(&str, &str)> =
        vec![("cookie", cookie_header), ("accept", "application/json")];
    if let Some(ct) = content_type {
        headers.push(("content-type", ct));
    }

    let resp = http
        .request(method, &url, &headers, body)
        .map_err(|e| SakaiError::Transport(creds.redact(&e, Some(cookie_header))))?;

    if !(200..300).contains(&resp.status) {
        return Err(SakaiError::Http(resp.status));
    }
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(SakaiError::Decode);
    }
    if resp.body.is_empty() {
        return Ok(json!({ "ok": true, "status": resp.status }));
    }
    if let Ok(val) = serde_json::from_slice::<Value>(&resp.body) {
        return Ok(val);
    }
    let text = std::str::from_utf8(&resp.body).map_err(|_| SakaiError::Decode)?;
    let trimmed = text.trim();
    if looks_like_html(trimmed) {
        return Err(SakaiError::Decode);
    }
    Ok(json!({ "ok": true, "status": resp.status, "result": trimmed }))
}
