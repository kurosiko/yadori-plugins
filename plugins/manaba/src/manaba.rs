use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;
use yadori_plugin_sdk::auth::{AuthFailureKind, redact_secrets};

use crate::html;

pub const DEFAULT_CT_PATH: &str = "ct";
const MAX_REDIRECTS: usize = 5;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MULTIPART_BASE_BOUNDARY: &str = "----yadori-manaba-boundary-7f3a9c2e";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManabaError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    InvalidInput(String),
    NotConfigured(&'static str),
    Http(u16),
    SessionExpired { pre_dispatch: bool },
    LoginFailed(&'static str),
    RedirectLimit,
    CrossHostRedirect,
    Transport(String),
    Decode(&'static str),
}

impl ManabaError {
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

impl fmt::Display for ManabaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include cookies, credentials, URLs, paths, or response bodies.
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid manaba configuration: {msg}"),
            Self::InvalidSite(msg) => write!(f, "invalid manaba site selection: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::NotConfigured(msg) => write!(f, "manaba plugin not configured: {msg}"),
            Self::Http(status) => write!(f, "manaba returned HTTP {status}"),
            Self::SessionExpired { .. } => {
                f.write_str("manaba session expired or authentication required")
            }
            Self::LoginFailed(msg) => write!(f, "manaba login failed: {msg}"),
            Self::RedirectLimit => f.write_str("manaba exceeded maximum redirect limit (5)"),
            Self::CrossHostRedirect => {
                f.write_str("manaba redirected to a different host; cookies were not forwarded")
            }
            Self::Transport(msg) => write!(f, "manaba transport failed: {msg}"),
            Self::Decode(msg) => write!(f, "manaba decode error: {msg}"),
        }
    }
}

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
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResp, String>;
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
            Self::Primary => (
                "manaba_session_cookie",
                "manaba_username",
                "manaba_password",
            ),
            Self::Site2 => (
                "site_2_manaba_session_cookie",
                "site_2_manaba_username",
                "site_2_manaba_password",
            ),
            Self::Site3 => (
                "site_3_manaba_session_cookie",
                "site_3_manaba_username",
                "site_3_manaba_password",
            ),
            Self::Site4 => (
                "site_4_manaba_session_cookie",
                "site_4_manaba_username",
                "site_4_manaba_password",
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
pub struct ManabaCredentials {
    pub session_cookie: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl ManabaCredentials {
    pub fn cookie(&self) -> Option<&str> {
        self.session_cookie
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

    pub fn auth_mode(&self) -> &'static str {
        match (self.cookie().is_some(), self.has_password_credentials()) {
            (true, true) => "cookie+password",
            (true, false) => "cookie",
            (false, true) => "password",
            (false, false) => "unconfigured",
        }
    }

    pub fn secret_values(&self) -> Vec<String> {
        let mut vals = Vec::new();
        if let Some(c) = self.cookie() {
            vals.push(c.to_string());
            let jar = CookieJar::from_raw_header(c);
            vals.extend(jar.secret_values());
        }
        if let Some(u) = self
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            vals.push(u.to_string());
        }
        if let Some(p) = self.password.as_deref().filter(|s| !s.is_empty()) {
            vals.push(p.to_string());
        }
        vals
    }
}

pub fn redact_with_values(msg: &str, values: &[String]) -> String {
    let refs: Vec<&str> = values.iter().map(String::as_str).collect();
    redact_secrets(msg, &refs)
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManabaConfig {
    pub base_url: String,
    #[serde(default)]
    pub ct_path: Option<String>,
}

impl ManabaConfig {
    pub fn normalized_base_url(&self) -> Result<String, ManabaError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .ok_or(ManabaError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        if trimmed.chars().any(char::is_whitespace)
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
        {
            return Err(ManabaError::InvalidConfig(
                "base_url must not contain credentials, query, fragment, or whitespace",
            ));
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(ManabaError::InvalidConfig("base_url host is empty"));
        }
        Ok(trimmed.to_string())
    }

    pub fn normalized_origin(&self) -> Result<String, ManabaError> {
        let base = self.normalized_base_url()?;
        let rest = base
            .strip_prefix("https://")
            .ok_or(ManabaError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(ManabaError::InvalidConfig("base_url host is empty"));
        }
        Ok(format!("https://{authority}"))
    }

    pub fn authority(&self) -> Result<String, ManabaError> {
        let base = self.normalized_base_url()?;
        let rest = base
            .strip_prefix("https://")
            .ok_or(ManabaError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(ManabaError::InvalidConfig("base_url host is empty"));
        }
        Ok(authority.to_ascii_lowercase())
    }

    pub fn host(&self) -> Result<String, ManabaError> {
        let authority = self.authority()?;
        let host = if let Some(ipv6) = authority.strip_prefix('[') {
            ipv6.split(']').next().unwrap_or(&authority)
        } else {
            authority.split(':').next().unwrap_or(&authority)
        };
        if host.is_empty() {
            return Err(ManabaError::InvalidConfig("base_url host is empty"));
        }
        Ok(host.to_ascii_lowercase())
    }

    pub fn normalized_ct_path(&self) -> Result<String, ManabaError> {
        validate_ct_path(self.ct_path.as_deref())
    }

    pub fn ct_url(&self, sub_path: &str) -> Result<String, ManabaError> {
        let base = self.normalized_base_url()?;
        let ct = self.normalized_ct_path()?;
        let sub = sub_path.trim_start_matches('/');
        if ct.is_empty() || base.ends_with(&format!("/{ct}")) {
            Ok(format!("{base}/{sub}"))
        } else {
            Ok(format!("{base}/{ct}/{sub}"))
        }
    }
}

pub fn validate_ct_path(raw: Option<&str>) -> Result<String, ManabaError> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_CT_PATH.to_string());
    };
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(DEFAULT_CT_PATH.to_string());
    }
    if trimmed.contains("://")
        || trimmed.contains("..")
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(ManabaError::InvalidConfig(
            "ct_path must be a safe relative path without '..', scheme, query, fragment, or whitespace",
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_id(raw: &str, label: &str) -> Result<String, ManabaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ManabaError::InvalidInput(format!(
            "'{label}' must contain only ASCII alphanumeric characters, '-' or '_'"
        )));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SiteEntryConfig {
    #[serde(default)]
    pub alias: Option<String>,
    pub base_url: String,
    #[serde(default)]
    pub ct_path: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ManabaMultiConfig {
    #[serde(default)]
    pub default_site: Option<String>,
    #[serde(default)]
    pub site_label: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub ct_path: Option<String>,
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
    pub config: ManabaConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, ManabaError> {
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

impl ManabaMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, ManabaError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry = |slot: SiteSlot,
                              alias: Option<String>,
                              base_url: String,
                              ct_path: Option<String>|
         -> Result<(), ManabaError> {
            let trimmed_url = base_url.trim();
            if trimmed_url.is_empty() {
                return Ok(());
            }
            let config = ManabaConfig {
                base_url: trimmed_url.to_string(),
                ct_path: clean_opt(&ct_path),
            };
            config.normalized_base_url()?;
            config.normalized_ct_path()?;

            let clean_alias = clean_opt(&alias);
            if let Some(ref a) = clean_alias {
                let lower = a.to_ascii_lowercase();
                if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                    return Err(ManabaError::InvalidConfig(
                        "site alias must not collide with another slot name",
                    ));
                }
                if !seen_aliases.insert(lower) {
                    return Err(ManabaError::InvalidConfig(
                        "duplicate site alias across configured manaba sites",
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
                self.ct_path.clone(),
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
                    entry.ct_path.clone(),
                )?;
            }
        }

        if sites.is_empty() {
            return Err(ManabaError::NotConfigured(
                "at least one manaba site base_url must be configured",
            ));
        }
        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, ManabaError> {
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
        Err(ManabaError::InvalidSite(format!(
            "unknown site; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, ManabaError> {
        Ok(self.resolve_site(None)?.identifier().to_string())
    }
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    percent_encode_into(input, &mut out);
    out
}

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

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, ManabaError> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let filtered: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if filtered.is_empty() {
        return Ok(Vec::new());
    }
    if !filtered.len().is_multiple_of(4) {
        return Err(ManabaError::Decode("invalid base64 length"));
    }
    let mut out = Vec::with_capacity(filtered.len() / 4 * 3);
    let chunks = filtered.as_chunks::<4>().0;
    for (ci, chunk) in chunks.iter().enumerate() {
        let is_last = ci + 1 == chunks.len();
        let a = val(chunk[0]).ok_or(ManabaError::Decode("invalid base64 character"))?;
        let b = val(chunk[1]).ok_or(ManabaError::Decode("invalid base64 character"))?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if (pad2 || pad3) && !is_last {
            return Err(ManabaError::Decode("unexpected base64 padding"));
        }
        if pad2 && !pad3 {
            return Err(ManabaError::Decode("invalid base64 padding"));
        }
        let c = if pad2 {
            0
        } else {
            val(chunk[2]).ok_or(ManabaError::Decode("invalid base64 character"))?
        };
        let d = if pad3 {
            0
        } else {
            val(chunk[3]).ok_or(ManabaError::Decode("invalid base64 character"))?
        };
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

#[derive(Debug, Clone)]
pub struct MultipartFile {
    pub field_name: String,
    pub filename: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

fn sanitize_header_token(input: &str) -> String {
    input
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '"'))
        .collect()
}

pub fn pick_multipart_boundary(fields: &[(String, String)], files: &[MultipartFile]) -> String {
    let mut boundary = MULTIPART_BASE_BOUNDARY.to_string();
    let mut suffix = 0u32;
    loop {
        let needle = boundary.as_bytes();
        let collides_field = fields.iter().any(|(k, v)| {
            contains_bytes(k.as_bytes(), needle) || contains_bytes(v.as_bytes(), needle)
        });
        let collides_file = files.iter().any(|f| contains_bytes(&f.data, needle));
        if !collides_field && !collides_file {
            return boundary;
        }
        suffix += 1;
        boundary = format!("{MULTIPART_BASE_BOUNDARY}-{suffix}");
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

pub fn build_multipart(
    boundary: &str,
    fields: &[(String, String)],
    files: &[MultipartFile],
) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in fields {
        let clean_name = sanitize_header_token(name);
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{clean_name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    for file in files {
        let clean_name = sanitize_header_token(&file.field_name);
        let clean_filename = sanitize_header_token(&file.filename);
        let clean_ct = sanitize_header_token(&file.content_type);
        let ct = if clean_ct.trim().is_empty() {
            "application/octet-stream"
        } else {
            clean_ct.trim()
        };
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{clean_name}\"; filename=\"{clean_filename}\"\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(format!("Content-Type: {ct}\r\n\r\n").as_bytes());
        body.extend_from_slice(&file.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CookieJar {
    cookies: BTreeMap<String, String>,
}

impl CookieJar {
    pub fn from_raw_header(raw: &str) -> Self {
        let mut jar = Self::default();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return jar;
        }
        // Strip accidental leading "Cookie:" prefix if user pasted full header line.
        let stripped = trimmed
            .strip_prefix("Cookie:")
            .or_else(|| trimmed.strip_prefix("cookie:"))
            .unwrap_or(trimmed)
            .trim();
        if !stripped.contains('=') {
            jar.cookies
                .insert("sessionid".to_string(), stripped.to_string());
            return jar;
        }
        for part in stripped.split(';') {
            let item = part.trim();
            if let Some((k, v)) = item.split_once('=') {
                let name = k.trim();
                let val = v.trim();
                if !name.is_empty() && !val.is_empty() {
                    jar.cookies.insert(name.to_string(), val.to_string());
                }
            }
        }
        jar
    }

    pub fn update_from_headers(&mut self, headers: &[(String, String)]) {
        for (k, v) in headers {
            if !k.eq_ignore_ascii_case("set-cookie") {
                continue;
            }
            let mut parts = v.split(';');
            let Some(first) = parts.next() else {
                continue;
            };
            let Some((raw_name, raw_val)) = first.split_once('=') else {
                continue;
            };
            let name = raw_name.trim();
            let val = raw_val.trim();
            if name.is_empty() {
                continue;
            }
            let expired = parts.any(|attr| {
                if let Some((ak, av)) = attr.split_once('=') {
                    ak.trim().eq_ignore_ascii_case("max-age") && av.trim() == "0"
                } else {
                    false
                }
            });
            if val.is_empty() || expired {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_string(), val.to_string());
            }
        }
    }

    pub fn cookie_header(&self) -> Option<String> {
        if self.cookies.is_empty() {
            return None;
        }
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        Some(pairs.join("; "))
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn secret_values(&self) -> Vec<String> {
        self.cookies.values().cloned().collect()
    }
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn split_authority_and_path(url: &str) -> Result<(String, String), ManabaError> {
    let rest = url
        .strip_prefix("https://")
        .ok_or(ManabaError::CrossHostRedirect)?;
    if rest.contains('@') || rest.chars().any(char::is_whitespace) {
        return Err(ManabaError::CrossHostRedirect);
    }
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(ManabaError::CrossHostRedirect);
    }
    Ok((authority.to_ascii_lowercase(), path.to_string()))
}

fn normalize_authority(authority: &str) -> String {
    let lower = authority.to_ascii_lowercase();
    lower.strip_suffix(":443").unwrap_or(&lower).to_string()
}

pub fn resolve_same_host_url(
    config: &ManabaConfig,
    current_url: &str,
    location: &str,
) -> Result<String, ManabaError> {
    let loc = location.trim();
    if loc.is_empty() {
        return Ok(current_url.to_string());
    }
    let expected_origin = config.normalized_origin()?;
    let expected_auth = normalize_authority(&config.authority()?);

    let resolved = if loc.starts_with("https://") || loc.starts_with("HTTPS://") {
        let normalized = format!("https://{}", &loc["https://".len()..]);
        let (auth, _) = split_authority_and_path(&normalized)?;
        if normalize_authority(&auth) != expected_auth {
            return Err(ManabaError::CrossHostRedirect);
        }
        normalized
    } else if loc.starts_with("http://") || loc.starts_with("HTTP://") {
        return Err(ManabaError::CrossHostRedirect);
    } else if let Some(rest) = loc.strip_prefix("//") {
        let candidate = format!("https://{rest}");
        let (auth, _) = split_authority_and_path(&candidate)?;
        if normalize_authority(&auth) != expected_auth {
            return Err(ManabaError::CrossHostRedirect);
        }
        candidate
    } else if loc.contains("://") {
        return Err(ManabaError::CrossHostRedirect);
    } else if loc.starts_with('/') {
        format!("{expected_origin}{loc}")
    } else {
        let base_no_query = current_url.split('?').next().unwrap_or(current_url);
        let base_no_frag = base_no_query.split('#').next().unwrap_or(base_no_query);
        let dir = match base_no_frag.rfind('/') {
            Some(idx) if idx > "https://".len() => &base_no_frag[..=idx],
            _ => {
                return Ok(format!("{expected_origin}/{loc}"));
            }
        };
        format!("{dir}{loc}")
    };

    let (auth, _) = split_authority_and_path(&resolved)?;
    if normalize_authority(&auth) != expected_auth {
        return Err(ManabaError::CrossHostRedirect);
    }
    Ok(resolved)
}

fn is_login_redirect_location(location: &str, ct_path: &str) -> bool {
    let lower = location.to_ascii_lowercase();
    let ct_login = format!("/{}/login", ct_path.to_ascii_lowercase());
    lower.contains(&ct_login)
        || lower.ends_with("/login")
        || lower.contains("/login?")
        || lower.contains("shibboleth.sso")
        || lower.contains("/saml")
        || lower.contains("/idp/")
        || lower.contains("/cas/login")
        || lower.contains("/sso/")
        || lower.contains("action=login")
}

struct RedirectRequest<'a> {
    method: &'a str,
    url: &'a str,
    extra_headers: &'a [(&'a str, &'a str)],
    body: Option<&'a [u8]>,
    check_login_redirect: bool,
    pre_dispatch: bool,
}

fn execute_with_redirects(
    config: &ManabaConfig,
    http: &dyn HttpClient,
    jar: &mut CookieJar,
    secrets: &[String],
    req: RedirectRequest<'_>,
) -> Result<(String, HttpResp), ManabaError> {
    let ct = config.normalized_ct_path()?;
    let mut method = req.method.to_string();
    let mut url = resolve_same_host_url(config, req.url, req.url)?;
    let mut body_owned: Option<Vec<u8>> = req.body.map(<[u8]>::to_vec);
    let mut send_extra_headers = true;

    for hop in 0..=MAX_REDIRECTS {
        let cookie_hdr = jar.cookie_header();
        let mut headers: Vec<(&str, &str)> = Vec::new();
        if send_extra_headers {
            headers.extend_from_slice(req.extra_headers);
        }
        if let Some(ref c) = cookie_hdr {
            headers.push(("cookie", c.as_str()));
        }

        let resp = http
            .request(&method, &url, &headers, body_owned.as_deref())
            .map_err(|e| {
                let mut all = secrets.to_vec();
                all.extend(jar.secret_values());
                ManabaError::Transport(redact_with_values(&e, &all))
            })?;

        if resp.body.len() > MAX_RESPONSE_BYTES {
            return Err(ManabaError::Decode("response body too large"));
        }
        jar.update_from_headers(&resp.headers);

        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS {
                return Err(ManabaError::RedirectLimit);
            }
            let Some(location) = header_value(&resp.headers, "location") else {
                return Ok((url, resp));
            };
            if req.check_login_redirect && is_login_redirect_location(location, &ct) {
                return Err(ManabaError::SessionExpired {
                    pre_dispatch: req.pre_dispatch,
                });
            }
            let next_url = resolve_same_host_url(config, &url, location)?;
            if matches!(resp.status, 301..=303) {
                method = "GET".to_string();
                body_owned = None;
                send_extra_headers = false;
            }
            url = next_url;
            continue;
        }

        return Ok((url, resp));
    }
    Err(ManabaError::RedirectLimit)
}

fn decode_utf8(body: &[u8]) -> Result<String, ManabaError> {
    Ok(String::from_utf8_lossy(body).into_owned())
}

pub fn login_with_password(
    config: &ManabaConfig,
    creds: &ManabaCredentials,
    http: &dyn HttpClient,
) -> Result<String, ManabaError> {
    let username = creds
        .username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let password = creds.password.as_deref().filter(|s| !s.is_empty());
    let (Some(username), Some(password)) = (username, password) else {
        return Err(ManabaError::NotConfigured(
            "secret 'manaba_session_cookie' (or both username and password for this site) is required",
        ));
    };

    let secrets = vec![username.to_string(), password.to_string()];
    let mut jar = CookieJar::default();
    let login_url = config.ct_url("login")?;

    let (page_url, get_resp) = execute_with_redirects(
        config,
        http,
        &mut jar,
        &secrets,
        RedirectRequest {
            method: "GET",
            url: &login_url,
            extra_headers: &[],
            body: None,
            check_login_redirect: false,
            pre_dispatch: true,
        },
    )?;
    if !(200..300).contains(&get_resp.status) {
        return Err(ManabaError::Http(get_resp.status));
    }
    let get_html = decode_utf8(&get_resp.body)?;
    let forms = html::extract_forms(&get_html);
    let login_form = forms
        .iter()
        .find(|f| f.is_login_form())
        .or_else(|| forms.first());

    let (action_url, mut fields) = if let Some(form) = login_form {
        let target = if form.action.is_empty() {
            page_url.clone()
        } else {
            resolve_same_host_url(config, &page_url, &form.action)?
        };
        let mut fs = form.hidden_fields();
        for (k, v) in form.submit_buttons().into_iter().take(1) {
            fs.push((k, v));
        }
        (target, fs)
    } else {
        (login_url, Vec::new())
    };

    fields
        .retain(|(k, _)| !k.eq_ignore_ascii_case("userid") && !k.eq_ignore_ascii_case("password"));
    fields.push(("userid".to_string(), username.to_string()));
    fields.push(("password".to_string(), password.to_string()));

    let encoded = encode_form(&fields);
    let headers = [("content-type", "application/x-www-form-urlencoded")];
    let (_, post_resp) = execute_with_redirects(
        config,
        http,
        &mut jar,
        &secrets,
        RedirectRequest {
            method: "POST",
            url: &action_url,
            extra_headers: &headers,
            body: Some(encoded.as_bytes()),
            check_login_redirect: false,
            pre_dispatch: false,
        },
    )?;
    if matches!(post_resp.status, 401 | 403) {
        return Err(ManabaError::LoginFailed("credentials rejected"));
    }
    if !(200..300).contains(&post_resp.status) {
        return Err(ManabaError::Http(post_resp.status));
    }
    let post_html = decode_utf8(&post_resp.body)?;
    if html::is_login_page(&post_html) {
        return Err(ManabaError::LoginFailed(
            "login page returned after submitting credentials",
        ));
    }
    jar.cookie_header()
        .ok_or(ManabaError::LoginFailed("no session cookie received"))
}

pub struct ManabaClient<'a> {
    pub config: &'a ManabaConfig,
    cookie_header: String,
    secrets: Vec<String>,
    http: &'a dyn HttpClient,
}

impl<'a> ManabaClient<'a> {
    pub fn new(
        config: &'a ManabaConfig,
        cookie_header: &str,
        extra_secrets: Vec<String>,
        http: &'a dyn HttpClient,
    ) -> Self {
        let mut secrets = extra_secrets;
        if !cookie_header.trim().is_empty() {
            secrets.push(cookie_header.trim().to_string());
            secrets.extend(CookieJar::from_raw_header(cookie_header).secret_values());
        }
        Self {
            config,
            cookie_header: cookie_header.to_string(),
            secrets,
            http,
        }
    }

    pub fn get_html(
        &self,
        sub_path: &str,
        pre_dispatch: bool,
    ) -> Result<(String, String), ManabaError> {
        let url = self.config.ct_url(sub_path)?;
        self.request_html("GET", &url, &[], None, pre_dispatch)
    }

    pub fn get_url_html(
        &self,
        url_or_rel: &str,
        current_url: &str,
        pre_dispatch: bool,
    ) -> Result<(String, String), ManabaError> {
        let url = resolve_same_host_url(self.config, current_url, url_or_rel)?;
        self.request_html("GET", &url, &[], None, pre_dispatch)
    }

    pub fn post_form_html(
        &self,
        action_url: &str,
        current_url: &str,
        form: &[(String, String)],
        pre_dispatch: bool,
    ) -> Result<(String, String), ManabaError> {
        let target = if action_url.trim().is_empty() {
            current_url.to_string()
        } else {
            resolve_same_host_url(self.config, current_url, action_url)?
        };
        let encoded = encode_form(form);
        let headers = [("content-type", "application/x-www-form-urlencoded")];
        self.request_html(
            "POST",
            &target,
            &headers,
            Some(encoded.as_bytes()),
            pre_dispatch,
        )
    }

    pub fn post_multipart_html(
        &self,
        action_url: &str,
        current_url: &str,
        fields: &[(String, String)],
        files: &[MultipartFile],
        pre_dispatch: bool,
    ) -> Result<(String, String), ManabaError> {
        let target = if action_url.trim().is_empty() {
            current_url.to_string()
        } else {
            resolve_same_host_url(self.config, current_url, action_url)?
        };
        let boundary = pick_multipart_boundary(fields, files);
        let ct = format!("multipart/form-data; boundary={boundary}");
        let body = build_multipart(&boundary, fields, files);
        let headers = [("content-type", ct.as_str())];
        self.request_html("POST", &target, &headers, Some(&body), pre_dispatch)
    }

    fn request_html(
        &self,
        method: &str,
        url: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&[u8]>,
        pre_dispatch: bool,
    ) -> Result<(String, String), ManabaError> {
        let mut jar = CookieJar::from_raw_header(&self.cookie_header);
        let (final_url, resp) = execute_with_redirects(
            self.config,
            self.http,
            &mut jar,
            &self.secrets,
            RedirectRequest {
                method,
                url,
                extra_headers,
                body,
                check_login_redirect: true,
                pre_dispatch,
            },
        )?;
        if matches!(resp.status, 401 | 403) {
            return Err(ManabaError::SessionExpired { pre_dispatch });
        }
        if !(200..300).contains(&resp.status) {
            return Err(ManabaError::Http(resp.status));
        }
        let html = decode_utf8(&resp.body)?;
        if html::is_login_page(&html) {
            return Err(ManabaError::SessionExpired { pre_dispatch });
        }
        Ok((final_url, html))
    }
}
