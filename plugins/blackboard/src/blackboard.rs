use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};

pub const OAUTH_TOKEN_PATH: &str = "/learn/api/public/v1/oauth2/token";
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MULTIPART_BOUNDARY_BASE: &str = "----YadoriBlackboardBoundary7MA4YWxkTrZu0gW";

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlackboardError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    InvalidInput(&'static str),
    NotConfigured(&'static str),
    Http(u16),
    OAuth { code: String },
    Transport(String),
    Decode,
}

impl BlackboardError {
    pub fn auth_failure_kind(&self) -> yadori_plugin_sdk::auth::AuthFailureKind {
        match self {
            Self::Http(401) => yadori_plugin_sdk::auth::AuthFailureKind::PreDispatchTokenRejected,
            _ => yadori_plugin_sdk::auth::AuthFailureKind::NotAuth,
        }
    }
}

impl fmt::Display for BlackboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include response bodies, URLs, or credentials in errors.
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid Blackboard configuration: {msg}"),
            Self::InvalidSite(msg) => write!(f, "invalid Blackboard site selection: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid Blackboard input: {msg}"),
            Self::NotConfigured(msg) => write!(f, "Blackboard plugin not configured: {msg}"),
            Self::Http(status) => write!(f, "Blackboard returned HTTP {status}"),
            Self::OAuth { code } => write!(f, "Blackboard OAuth request rejected ({code})"),
            Self::Transport(msg) => write!(f, "Blackboard transport failed: {msg}"),
            Self::Decode => f.write_str("invalid Blackboard JSON response"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: Option<String>,
    error: Option<String>,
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

    pub const fn secret_keys(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Primary => (
                "bb_access_token",
                "bb_refresh_token",
                "bb_client_id",
                "bb_client_secret",
            ),
            Self::Site2 => (
                "site_2_bb_access_token",
                "site_2_bb_refresh_token",
                "site_2_bb_client_id",
                "site_2_bb_client_secret",
            ),
            Self::Site3 => (
                "site_3_bb_access_token",
                "site_3_bb_refresh_token",
                "site_3_bb_client_id",
                "site_3_bb_client_secret",
            ),
            Self::Site4 => (
                "site_4_bb_access_token",
                "site_4_bb_refresh_token",
                "site_4_bb_client_id",
                "site_4_bb_client_secret",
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
pub struct BlackboardCredentials {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

impl BlackboardCredentials {
    pub fn static_access_token(&self) -> Option<&str> {
        self.access_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn clean_refresh_token(&self) -> Option<&str> {
        self.refresh_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn clean_client_id(&self) -> Option<&str> {
        self.client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn clean_client_secret(&self) -> Option<&str> {
        self.client_secret.as_deref().filter(|s| !s.is_empty())
    }

    pub fn has_client_credentials(&self) -> bool {
        self.clean_client_id().is_some() && self.clean_client_secret().is_some()
    }

    pub fn has_token_fallback(&self) -> bool {
        self.has_client_credentials()
    }

    pub fn auth_mode(&self) -> &'static str {
        let has_tok = self.static_access_token().is_some();
        let has_client = self.has_client_credentials();
        let has_refresh = self.clean_refresh_token().is_some();
        match (has_tok, has_client, has_refresh) {
            (true, true, true) => "token+refresh",
            (true, true, false) => "token+client_credentials",
            (true, false, _) => "token",
            (false, true, true) => "refresh_token",
            (false, true, false) => "client_credentials",
            (false, false, _) => "unconfigured",
        }
    }

    pub fn secret_values<'a>(&'a self, extra: &[&'a str]) -> Vec<&'a str> {
        let mut secrets = Vec::new();
        for opt in [&self.access_token, &self.refresh_token, &self.client_secret] {
            if let Some(raw) = opt.as_deref()
                && !raw.is_empty()
            {
                secrets.push(raw);
                let trimmed = raw.trim();
                if !trimmed.is_empty() && trimmed != raw {
                    secrets.push(trimmed);
                }
            }
        }
        for val in extra {
            if !val.is_empty() {
                secrets.push(val);
                let trimmed = val.trim();
                if !trimmed.is_empty() && trimmed != *val {
                    secrets.push(trimmed);
                }
            }
        }
        secrets
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct BlackboardConfig {
    pub base_url: String,
}

impl BlackboardConfig {
    pub fn normalized_base_url(&self) -> Result<String, BlackboardError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .ok_or(BlackboardError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        if trimmed.chars().any(char::is_whitespace)
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
        {
            return Err(BlackboardError::InvalidConfig(
                "base_url must not contain credentials, query, fragment, or whitespace",
            ));
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(BlackboardError::InvalidConfig("base_url host is empty"));
        }
        Ok(trimmed.to_string())
    }

    pub fn host(&self) -> Result<String, BlackboardError> {
        let normalized = self.normalized_base_url()?;
        let rest = normalized
            .strip_prefix("https://")
            .ok_or(BlackboardError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        let host = if let Some(ipv6) = authority.strip_prefix('[') {
            ipv6.split(']').next().unwrap_or(authority)
        } else {
            authority.split(':').next().unwrap_or(authority)
        };
        if host.is_empty() {
            return Err(BlackboardError::InvalidConfig("base_url host is empty"));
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
pub struct BlackboardMultiConfig {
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
    pub config: BlackboardConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, BlackboardError> {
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

impl BlackboardMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, BlackboardError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry = |slot: SiteSlot,
                              alias: Option<String>,
                              base_url: String|
         -> Result<(), BlackboardError> {
            let trimmed_url = base_url.trim();
            if trimmed_url.is_empty() {
                return Ok(());
            }
            let config = BlackboardConfig {
                base_url: trimmed_url.to_string(),
            };
            config.normalized_base_url()?;
            let clean_alias = clean_opt(&alias);
            if let Some(ref a) = clean_alias {
                let lower = a.to_ascii_lowercase();
                if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                    return Err(BlackboardError::InvalidConfig(
                        "site alias must not collide with another slot name",
                    ));
                }
                if !seen_aliases.insert(lower) {
                    return Err(BlackboardError::InvalidConfig(
                        "duplicate site alias across configured Blackboard sites",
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
            return Err(BlackboardError::NotConfigured(
                "at least one Blackboard site base_url must be configured",
            ));
        }
        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, BlackboardError> {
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
        Err(BlackboardError::InvalidSite(format!(
            "unknown site; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, BlackboardError> {
        Ok(self.resolve_site(None)?.identifier().to_string())
    }
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    percent_encode_into(input, &mut out);
    out
}

pub fn encode_path_segment(segment: &str) -> Result<String, BlackboardError> {
    let trimmed = segment.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err(BlackboardError::InvalidInput("invalid path segment"));
    }
    Ok(percent_encode(trimmed))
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
        String::new()
    } else {
        format!("?{}", encode_form(params))
    }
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

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, BlackboardError> {
    let filtered: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\r' | b'\n' | b'\t'))
        .collect();
    if filtered.is_empty() {
        return Ok(Vec::new());
    }
    if !filtered.len().is_multiple_of(4) {
        return Err(BlackboardError::InvalidInput("invalid base64 length"));
    }

    let val = |b: u8| -> Result<u8, BlackboardError> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(BlackboardError::InvalidInput("invalid base64 character")),
        }
    };

    let mut out = Vec::with_capacity((filtered.len() / 4) * 3);
    let last_chunk_idx = filtered.len() / 4 - 1;
    for (idx, chunk) in filtered.as_chunks::<4>().0.iter().enumerate() {
        let p2 = chunk[2] == b'=';
        let p3 = chunk[3] == b'=';
        if (p2 || p3) && idx != last_chunk_idx {
            return Err(BlackboardError::InvalidInput("invalid base64 padding"));
        }
        if p2 && !p3 {
            return Err(BlackboardError::InvalidInput("invalid base64 padding"));
        }
        let n0 = val(chunk[0])? as u32;
        let n1 = val(chunk[1])? as u32;
        let n2 = if p2 { 0 } else { val(chunk[2])? as u32 };
        let n3 = if p3 { 0 } else { val(chunk[3])? as u32 };
        let triple = (n0 << 18) | (n1 << 12) | (n2 << 6) | n3;
        out.push(((triple >> 16) & 0xFF) as u8);
        if !p2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if !p3 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

pub fn build_multipart_file(
    field_name: &str,
    filename: &str,
    content_type: &str,
    content: &[u8],
) -> Result<(String, Vec<u8>), BlackboardError> {
    let clean_field = field_name.trim();
    let clean_name = filename.trim();
    let clean_ct = content_type.trim();
    if clean_field.is_empty()
        || clean_field
            .bytes()
            .any(|b| matches!(b, b'\r' | b'\n' | b'\0' | b'"' | b'\\'))
    {
        return Err(BlackboardError::InvalidInput(
            "invalid multipart field name",
        ));
    }
    if clean_name.is_empty()
        || clean_name
            .bytes()
            .any(|b| matches!(b, b'\r' | b'\n' | b'\0'))
    {
        return Err(BlackboardError::InvalidInput("invalid upload filename"));
    }
    if clean_ct.is_empty() || clean_ct.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
        return Err(BlackboardError::InvalidInput("invalid upload content_type"));
    }

    let mut boundary = MULTIPART_BOUNDARY_BASE.to_string();
    let mut suffix = 0u32;
    while contains_bytes(content, boundary.as_bytes()) {
        suffix += 1;
        boundary = format!("{MULTIPART_BOUNDARY_BASE}{suffix}");
    }

    let escaped_name = clean_name.replace('\\', "\\\\").replace('"', "\\\"");
    let mut body = Vec::with_capacity(content.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{clean_field}\"; filename=\"{escaped_name}\"\r\nContent-Type: {clean_ct}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(content);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let header = format!("multipart/form-data; boundary={boundary}");
    Ok((header, body))
}

pub fn acquire_oauth_token(
    config: &BlackboardConfig,
    creds: &BlackboardCredentials,
    http: &dyn HttpClient,
) -> Result<String, BlackboardError> {
    let (Some(client_id), Some(client_secret)) =
        (creds.clean_client_id(), creds.clean_client_secret())
    else {
        return Err(BlackboardError::NotConfigured(
            "secret 'bb_access_token' (or client_id and client_secret for this site) is required",
        ));
    };

    let base = config.normalized_base_url()?;
    let url = format!("{base}{OAUTH_TOKEN_PATH}");
    let basic_raw = format!("{client_id}:{client_secret}");
    let basic_b64 = base64_encode(basic_raw.as_bytes());
    let auth_header = format!("Basic {basic_b64}");

    let form = if let Some(refresh_token) = creds.clean_refresh_token() {
        vec![
            ("grant_type".to_string(), "refresh_token".to_string()),
            ("refresh_token".to_string(), refresh_token.to_string()),
        ]
    } else {
        vec![("grant_type".to_string(), "client_credentials".to_string())]
    };
    let form_body = encode_form(&form);
    let headers = [
        ("authorization", auth_header.as_str()),
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "application/json"),
    ];

    let secrets = creds.secret_values(&[basic_b64.as_str(), auth_header.as_str()]);
    let resp = http
        .request("POST", &url, &headers, Some(form_body.as_bytes()))
        .map_err(|e| {
            BlackboardError::Transport(yadori_plugin_sdk::auth::redact_secrets(&e, &secrets))
        })?;
    if !(200..300).contains(&resp.status) {
        return Err(BlackboardError::Http(resp.status));
    }
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(BlackboardError::Decode);
    }
    let parsed: OAuthTokenResponse =
        serde_json::from_slice(&resp.body).map_err(|_| BlackboardError::Decode)?;
    if let Some(tok) = parsed
        .access_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Ok(tok);
    }
    if let Some(code) = parsed.error.filter(|s| !s.trim().is_empty()) {
        return Err(BlackboardError::OAuth { code });
    }
    Err(BlackboardError::Decode)
}

pub struct ApiSession<'a> {
    pub config: &'a BlackboardConfig,
    pub creds: &'a BlackboardCredentials,
    pub token: &'a str,
    pub http: &'a dyn HttpClient,
}

impl ApiSession<'_> {
    pub fn request(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body: Option<(&str, &[u8])>,
    ) -> Result<Value, BlackboardError> {
        let base = self.config.normalized_base_url()?;
        let url = format!("{base}{path}{}", build_query(query));
        let auth_header = format!("Bearer {}", self.token);
        let mut headers = vec![
            ("authorization", auth_header.as_str()),
            ("accept", "application/json"),
        ];
        let payload_bytes = if let Some((content_type, bytes)) = body {
            headers.push(("content-type", content_type));
            Some(bytes)
        } else {
            None
        };

        let secrets = self
            .creds
            .secret_values(&[self.token, auth_header.as_str()]);
        let resp = self
            .http
            .request(method, &url, &headers, payload_bytes)
            .map_err(|e| {
                BlackboardError::Transport(yadori_plugin_sdk::auth::redact_secrets(&e, &secrets))
            })?;
        if !(200..300).contains(&resp.status) {
            return Err(BlackboardError::Http(resp.status));
        }
        if resp.body.len() > MAX_RESPONSE_BYTES {
            return Err(BlackboardError::Decode);
        }
        if resp.status == 204 || resp.body.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(json!({ "ok": true, "status": resp.status }));
        }
        serde_json::from_slice::<Value>(&resp.body).map_err(|_| BlackboardError::Decode)
    }

    pub fn json(
        &self,
        method: &str,
        path: &str,
        payload: &Value,
    ) -> Result<Value, BlackboardError> {
        let bytes = serde_json::to_vec(payload).map_err(|_| BlackboardError::Decode)?;
        self.request(method, path, &[], Some(("application/json", &bytes)))
    }
}
