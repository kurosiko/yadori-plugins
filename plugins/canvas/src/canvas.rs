use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, redact_secrets};

pub const OAUTH_TOKEN_ENDPOINT: &str = "login/oauth2/token";
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_UPLOAD_BYTES: usize = 16 * 1024 * 1024;
const MAX_ERROR_MESSAGE_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    NotConfigured(&'static str),
    InvalidInput(&'static str),
    Api {
        status: u16,
        message: Option<String>,
    },
    UploadHttp(u16),
    Transport(String),
    Decode(&'static str),
}

impl CanvasError {
    pub fn auth_failure_kind(&self) -> AuthFailureKind {
        match self {
            Self::Api { status: 401, .. } => AuthFailureKind::PreDispatchTokenRejected,
            _ => AuthFailureKind::NotAuth,
        }
    }
}

impl fmt::Display for CanvasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include unredacted bodies, URLs, or secrets in errors.
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid Canvas configuration: {msg}"),
            Self::InvalidSite(msg) => write!(f, "invalid Canvas site selection: {msg}"),
            Self::NotConfigured(msg) => write!(f, "Canvas plugin not configured: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid Canvas request: {msg}"),
            Self::Api {
                status,
                message: Some(msg),
            } => write!(f, "Canvas returned HTTP {status}: {msg}"),
            Self::Api {
                status,
                message: None,
            } => write!(f, "Canvas returned HTTP {status}"),
            Self::UploadHttp(status) => write!(f, "Canvas file upload returned HTTP {status}"),
            Self::Transport(msg) => write!(f, "Canvas transport failed: {msg}"),
            Self::Decode(msg) => write!(f, "invalid Canvas response: {msg}"),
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

    /// Returns `(access_token, refresh_token, client_id, client_secret)` secret keys for this slot.
    pub const fn secret_keys(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Primary => (
                "canvas_token",
                "canvas_refresh_token",
                "canvas_client_id",
                "canvas_client_secret",
            ),
            Self::Site2 => (
                "site_2_canvas_token",
                "site_2_canvas_refresh_token",
                "site_2_canvas_client_id",
                "site_2_canvas_client_secret",
            ),
            Self::Site3 => (
                "site_3_canvas_token",
                "site_3_canvas_refresh_token",
                "site_3_canvas_client_id",
                "site_3_canvas_client_secret",
            ),
            Self::Site4 => (
                "site_4_canvas_token",
                "site_4_canvas_refresh_token",
                "site_4_canvas_client_id",
                "site_4_canvas_client_secret",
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
pub struct CanvasCredentials {
    pub token: Option<String>,
    pub refresh_token: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

impl CanvasCredentials {
    pub fn access_token(&self) -> Option<&str> {
        self.token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn refresh_token_value(&self) -> Option<&str> {
        self.refresh_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn client_id_value(&self) -> Option<&str> {
        self.client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn client_secret_value(&self) -> Option<&str> {
        self.client_secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn has_refresh_credentials(&self) -> bool {
        self.refresh_token_value().is_some()
            && self.client_id_value().is_some()
            && self.client_secret_value().is_some()
    }

    pub fn auth_mode(&self) -> &'static str {
        match (
            self.access_token().is_some(),
            self.has_refresh_credentials(),
        ) {
            (true, true) => "token+oauth_refresh",
            (true, false) => "token",
            (false, true) => "oauth_refresh",
            (false, false) => "unconfigured",
        }
    }

    pub fn secret_values(&self) -> Vec<&str> {
        let mut secrets = Vec::with_capacity(3);
        if let Some(v) = self.access_token() {
            secrets.push(v);
        }
        if let Some(v) = self.refresh_token_value() {
            secrets.push(v);
        }
        if let Some(v) = self.client_secret_value() {
            secrets.push(v);
        }
        secrets
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CanvasConfig {
    pub base_url: String,
}

impl CanvasConfig {
    pub fn normalized_base_url(&self) -> Result<String, CanvasError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        let rest = trimmed
            .strip_prefix("https://")
            .ok_or(CanvasError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        if trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
        {
            return Err(CanvasError::InvalidConfig(
                "base_url must not contain credentials, query, fragment, or whitespace",
            ));
        }
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return Err(CanvasError::InvalidConfig("base_url host is empty"));
        }
        parse_authority_host_port(authority)
            .map_err(|_| CanvasError::InvalidConfig("base_url host or port is invalid"))?;
        Ok(trimmed.to_string())
    }

    pub fn host(&self) -> Result<String, CanvasError> {
        let normalized = self.normalized_base_url()?;
        let (host, _) = parse_https_origin(&normalized)?;
        Ok(host)
    }

    pub fn origin(&self) -> Result<(String, u16), CanvasError> {
        let normalized = self.normalized_base_url()?;
        parse_https_origin(&normalized)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SiteEntryConfig {
    #[serde(default)]
    pub alias: Option<String>,
    pub base_url: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CanvasMultiConfig {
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
    pub config: CanvasConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, CanvasError> {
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

impl CanvasMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, CanvasError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry =
            |slot: SiteSlot, alias: Option<String>, base_url: String| -> Result<(), CanvasError> {
                let trimmed_url = base_url.trim();
                if trimmed_url.is_empty() {
                    return Ok(());
                }
                let config = CanvasConfig {
                    base_url: trimmed_url.to_string(),
                };
                config.normalized_base_url()?;
                let clean_alias = clean_opt(&alias);
                if let Some(ref a) = clean_alias {
                    let lower = a.to_ascii_lowercase();
                    if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                        return Err(CanvasError::InvalidConfig(
                            "site alias must not collide with another slot name",
                        ));
                    }
                    if !seen_aliases.insert(lower) {
                        return Err(CanvasError::InvalidConfig(
                            "duplicate site alias across configured Canvas sites",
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
            return Err(CanvasError::NotConfigured(
                "at least one Canvas site base_url must be configured",
            ));
        }
        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, CanvasError> {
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
        Err(CanvasError::InvalidSite(format!(
            "unknown site; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, CanvasError> {
        Ok(self.resolve_site(None)?.identifier().to_string())
    }
}

pub fn validate_https_url(raw: &str) -> Result<String, CanvasError> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or(CanvasError::InvalidInput("URL must use https:// scheme"))?;
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) || trimmed.contains('#') {
        return Err(CanvasError::InvalidInput(
            "URL must not contain whitespace, control characters, or fragment",
        ));
    }
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return Err(CanvasError::InvalidInput(
            "URL authority must be non-empty and must not contain credentials",
        ));
    }
    parse_authority_host_port(authority)?;
    Ok(trimmed.to_string())
}

fn parse_authority_host_port(authority: &str) -> Result<(String, u16), CanvasError> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let (ipv6, tail) = after_open
            .split_once(']')
            .ok_or(CanvasError::InvalidInput("unclosed IPv6 host literal"))?;
        if ipv6.is_empty() {
            return Err(CanvasError::InvalidInput("URL host is empty"));
        }
        let port = if tail.is_empty() {
            443
        } else if let Some(port_str) = tail.strip_prefix(':') {
            parse_port(port_str)?
        } else {
            return Err(CanvasError::InvalidInput("invalid port syntax in URL"));
        };
        Ok((ipv6.to_ascii_lowercase(), port))
    } else if let Some((host, port_str)) = authority.split_once(':') {
        if host.is_empty() {
            return Err(CanvasError::InvalidInput("URL host is empty"));
        }
        Ok((host.to_ascii_lowercase(), parse_port(port_str)?))
    } else {
        if authority.is_empty() {
            return Err(CanvasError::InvalidInput("URL host is empty"));
        }
        Ok((authority.to_ascii_lowercase(), 443))
    }
}

fn parse_port(port_str: &str) -> Result<u16, CanvasError> {
    let port: u16 = port_str
        .parse()
        .map_err(|_| CanvasError::InvalidInput("invalid port number in URL"))?;
    if port == 0 {
        return Err(CanvasError::InvalidInput("URL port must be non-zero"));
    }
    Ok(port)
}

pub fn parse_https_origin(url: &str) -> Result<(String, u16), CanvasError> {
    let validated = validate_https_url(url)?;
    let rest = validated
        .strip_prefix("https://")
        .ok_or(CanvasError::InvalidInput("URL must use https:// scheme"))?;
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    parse_authority_host_port(&rest[..authority_end])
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

pub fn encode_pairs(pairs: &[(String, String)]) -> String {
    let mut out = String::new();
    for (idx, (k, v)) in pairs.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        percent_encode_into(k, &mut out);
        out.push('=');
        percent_encode_into(v, &mut out);
    }
    out
}

pub fn append_query(base_url: String, query: &[(String, String)]) -> String {
    if query.is_empty() {
        return base_url;
    }
    let sep = if base_url.contains('?') { '&' } else { '?' };
    format!("{base_url}{sep}{}", encode_pairs(query))
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, CanvasError> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if !clean.len().is_multiple_of(4) {
        return Err(CanvasError::Decode("invalid base64 length"));
    }

    let max_encoded = (MAX_UPLOAD_BYTES.div_ceil(3)).saturating_mul(4);
    if clean.len() > max_encoded {
        return Err(CanvasError::InvalidInput(
            "file exceeds maximum upload size",
        ));
    }

    let decode_char = |b: u8| -> Result<u8, CanvasError> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(CanvasError::Decode("invalid base64 character")),
        }
    };

    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    let (chunks, _) = clean.as_chunks::<4>();
    let total_chunks = chunks.len();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == total_chunks;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if (pad2 || pad3) && !is_last {
            return Err(CanvasError::Decode("unexpected base64 padding"));
        }
        if pad2 && !pad3 {
            return Err(CanvasError::Decode("malformed base64 padding"));
        }

        let a = decode_char(chunk[0])?;
        let b = decode_char(chunk[1])?;
        out.push((a << 2) | (b >> 4));

        if !pad2 {
            let c = decode_char(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if !pad3 {
                let d = decode_char(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }

    if out.len() > MAX_UPLOAD_BYTES {
        return Err(CanvasError::InvalidInput(
            "file exceeds maximum upload size",
        ));
    }
    Ok(out)
}

fn sanitize_header_param(value: &str) -> String {
    value
        .chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '\0' | '"' | '\\'))
        .collect()
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

pub fn pick_multipart_boundary(fields: &[(String, String)], file_bytes: &[u8]) -> String {
    let mut counter: u32 = 0;
    loop {
        let candidate = if counter == 0 {
            "----yadori-canvas-upload-boundary-7f3a9c".to_string()
        } else {
            format!("----yadori-canvas-upload-boundary-7f3a9c-{counter}")
        };
        let b = candidate.as_bytes();
        let collision = contains_bytes(file_bytes, b)
            || fields
                .iter()
                .any(|(k, v)| contains_bytes(k.as_bytes(), b) || contains_bytes(v.as_bytes(), b));
        if !collision {
            return candidate;
        }
        counter = counter.saturating_add(1);
    }
}

pub fn build_multipart_body(
    boundary: &str,
    fields: &[(String, String)],
    file_field: &str,
    filename: &str,
    content_type: &str,
    file_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(file_bytes.len() + fields.len() * 128 + 256);
    for (name, value) in fields {
        let safe_name = sanitize_header_param(name);
        body.extend_from_slice(b"--");
        body.extend_from_slice(boundary.as_bytes());
        body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
        body.extend_from_slice(safe_name.as_bytes());
        body.extend_from_slice(b"\"\r\n\r\n");
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    let safe_file_field = sanitize_header_param(file_field);
    let safe_filename = sanitize_header_param(filename);
    let safe_content_type = content_type
        .chars()
        .filter(|&c| !matches!(c, '\r' | '\n' | '\0'))
        .collect::<String>();

    body.extend_from_slice(b"--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"\r\nContent-Disposition: form-data; name=\"");
    body.extend_from_slice(safe_file_field.as_bytes());
    body.extend_from_slice(b"\"; filename=\"");
    body.extend_from_slice(safe_filename.as_bytes());
    body.extend_from_slice(b"\"\r\nContent-Type: ");
    body.extend_from_slice(safe_content_type.as_bytes());
    body.extend_from_slice(b"\r\n\r\n");
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(b"\r\n--");
    body.extend_from_slice(boundary.as_bytes());
    body.extend_from_slice(b"--\r\n");
    body
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: Option<String>,
}

fn extract_error_message(body: &[u8], secrets: &[&str]) -> Option<String> {
    let val: Value = serde_json::from_slice(body).ok()?;
    let raw = val
        .get("errors")
        .and_then(|errs| {
            if let Some(arr) = errs.as_array() {
                arr.iter()
                    .find_map(|item| item.get("message").and_then(Value::as_str))
            } else if let Some(obj) = errs.as_object() {
                obj.values().find_map(|v| {
                    v.as_array()
                        .and_then(|arr| arr.first())
                        .and_then(|item| item.get("message").and_then(Value::as_str))
                })
            } else {
                None
            }
        })
        .or_else(|| val.get("message").and_then(Value::as_str))
        .or_else(|| val.get("error_description").and_then(Value::as_str))
        .or_else(|| val.get("error").and_then(Value::as_str))?;

    let sanitized = redact_secrets(raw, secrets)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let trimmed = sanitized.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(MAX_ERROR_MESSAGE_CHARS).collect();
    Some(truncated)
}

fn redact_with_extra(message: &str, base_secrets: &[&str], extra_token: Option<&str>) -> String {
    let mut all = Vec::with_capacity(base_secrets.len() + 1);
    all.extend_from_slice(base_secrets);
    if let Some(tok) = extra_token.filter(|s| !s.is_empty()) {
        all.push(tok);
    }
    redact_secrets(message, &all)
}

pub fn refresh_oauth_token(
    config: &CanvasConfig,
    creds: &CanvasCredentials,
    http: &dyn HttpClient,
) -> Result<String, CanvasError> {
    let (Some(refresh_token), Some(client_id), Some(client_secret)) = (
        creds.refresh_token_value(),
        creds.client_id_value(),
        creds.client_secret_value(),
    ) else {
        return Err(CanvasError::NotConfigured(
            "secret 'canvas_token' (or refresh_token, client_id, and client_secret for this site) is required",
        ));
    };

    let base = config.normalized_base_url()?;
    let url = format!("{base}/{OAUTH_TOKEN_ENDPOINT}");
    let form = encode_pairs(&[
        ("grant_type".into(), "refresh_token".into()),
        ("client_id".into(), client_id.into()),
        ("client_secret".into(), client_secret.into()),
        ("refresh_token".into(), refresh_token.into()),
    ]);
    let secrets = creds.secret_values();
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "application/json"),
    ];
    let resp = http
        .request("POST", &url, &headers, Some(form.as_bytes()))
        .map_err(|e| CanvasError::Transport(redact_secrets(&e, &secrets)))?;
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(CanvasError::Decode("OAuth response too large"));
    }
    if !(200..300).contains(&resp.status) {
        return Err(CanvasError::Api {
            status: resp.status,
            message: extract_error_message(&resp.body, &secrets),
        });
    }
    let parsed: OAuthTokenResponse = serde_json::from_slice(&resp.body)
        .map_err(|_| CanvasError::Decode("invalid OAuth token JSON"))?;
    parsed
        .access_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or(CanvasError::Decode("OAuth response missing access_token"))
}

pub struct ApiClient<'a> {
    pub config: &'a CanvasConfig,
    pub token: &'a str,
    pub redact_list: &'a [&'a str],
    pub http: &'a dyn HttpClient,
}

impl<'a> ApiClient<'a> {
    pub fn request(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body_json: Option<&Value>,
    ) -> Result<Value, CanvasError> {
        api_request(self, method, path, query, body_json)
    }

    pub fn upload_submission_file(
        &self,
        params: UploadFileParams<'_>,
    ) -> Result<Value, CanvasError> {
        upload_submission_file(self, params)
    }
}

pub fn api_request(
    client: &ApiClient<'_>,
    method: &str,
    path: &str,
    query: &[(String, String)],
    body_json: Option<&Value>,
) -> Result<Value, CanvasError> {
    let base = client.config.normalized_base_url()?;
    let url = append_query(format!("{base}{path}"), query);
    let auth_header = format!("Bearer {}", client.token);
    let body_bytes = match body_json {
        Some(v) => {
            Some(serde_json::to_vec(v).map_err(|_| CanvasError::Decode("failed to encode JSON"))?)
        }
        None => None,
    };

    let mut headers = vec![
        ("authorization", auth_header.as_str()),
        ("accept", "application/json"),
    ];
    if body_bytes.is_some() {
        headers.push(("content-type", "application/json"));
    }

    let resp = client
        .http
        .request(method, &url, &headers, body_bytes.as_deref())
        .map_err(|e| {
            CanvasError::Transport(redact_with_extra(
                &e,
                client.redact_list,
                Some(client.token),
            ))
        })?;
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(CanvasError::Decode("response body too large"));
    }
    if !(200..300).contains(&resp.status) {
        let mut all = Vec::with_capacity(client.redact_list.len() + 1);
        all.extend_from_slice(client.redact_list);
        if !client.token.is_empty() {
            all.push(client.token);
        }
        return Err(CanvasError::Api {
            status: resp.status,
            message: extract_error_message(&resp.body, &all),
        });
    }
    if resp.status == 204 || resp.body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&resp.body).map_err(|_| CanvasError::Decode("invalid JSON response"))
}

fn find_header<'a>(headers: &'a [(String, String)], name_lower: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name_lower))
        .map(|(_, v)| v.as_str())
}

fn json_value_to_param(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub struct UploadFileParams<'a> {
    pub course_id: u64,
    pub assignment_id: u64,
    pub filename: &'a str,
    pub content_type: &'a str,
    pub filecontent_base64: &'a str,
}

/// Performs Canvas's 3-step submission file upload:
/// 1. Request upload slot via Canvas REST API (with Bearer token; HTTP 401 is retryable).
/// 2. POST multipart/form-data to `upload_url` (no Canvas Bearer token).
/// 3. On 301/302/303 redirect, GET `Location` attaching Bearer token ONLY if same origin.
pub fn upload_submission_file(
    client: &ApiClient<'_>,
    params: UploadFileParams<'_>,
) -> Result<Value, CanvasError> {
    let filename = params.filename.trim();
    if filename.is_empty()
        || filename == "."
        || filename == ".."
        || filename
            .chars()
            .any(|c| matches!(c, '\0' | '\r' | '\n' | '/' | '\\'))
    {
        return Err(CanvasError::InvalidInput("invalid filename"));
    }
    let content_type = params.content_type.trim();
    if content_type.is_empty()
        || content_type
            .chars()
            .any(|c| matches!(c, '\0' | '\r' | '\n'))
    {
        return Err(CanvasError::InvalidInput("invalid content_type"));
    }

    let file_bytes = base64_decode(params.filecontent_base64)?;
    let base_origin = client.config.origin()?;

    // Step 1: Notify Canvas and obtain upload_url + upload_params.
    let step1_path = format!(
        "/api/v1/courses/{}/assignments/{}/submissions/self/files",
        params.course_id, params.assignment_id
    );
    let step1_body = json!({
        "name": filename,
        "size": file_bytes.len(),
        "content_type": content_type,
    });
    let slot = api_request(client, "POST", &step1_path, &[], Some(&step1_body))?;

    let upload_url = slot
        .get("upload_url")
        .and_then(Value::as_str)
        .ok_or(CanvasError::Decode("upload slot missing upload_url"))?;
    let validated_upload_url = validate_https_url(upload_url)?;

    let upload_params_obj = slot
        .get("upload_params")
        .and_then(Value::as_object)
        .ok_or(CanvasError::Decode("upload slot missing upload_params"))?;
    let fields: Vec<(String, String)> = upload_params_obj
        .iter()
        .map(|(k, v)| (k.clone(), json_value_to_param(v)))
        .collect();

    // Step 2: Upload bytes as multipart/form-data to upload_url (without Bearer token).
    let boundary = pick_multipart_boundary(&fields, &file_bytes);
    let multipart = build_multipart_body(
        &boundary,
        &fields,
        "file",
        filename,
        content_type,
        &file_bytes,
    );
    let content_type_header = format!("multipart/form-data; boundary={boundary}");
    let step2_headers = [
        ("content-type", content_type_header.as_str()),
        ("accept", "application/json"),
    ];
    let step2_resp = client
        .http
        .request(
            "POST",
            &validated_upload_url,
            &step2_headers,
            Some(&multipart),
        )
        .map_err(|e| {
            CanvasError::Transport(redact_with_extra(
                &e,
                client.redact_list,
                Some(client.token),
            ))
        })?;
    if step2_resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(CanvasError::Decode("upload response too large"));
    }

    // Step 3: Follow 301/302/303 confirmation redirect, sending Bearer only for same origin.
    if matches!(step2_resp.status, 301..=303) {
        let location = find_header(&step2_resp.headers, "location")
            .ok_or(CanvasError::Decode("upload redirect missing Location"))?;
        let validated_location = validate_https_url(location)?;
        let loc_origin = parse_https_origin(&validated_location)?;
        let auth_header = format!("Bearer {}", client.token);
        let step3_resp = if loc_origin == base_origin {
            let hdrs = [
                ("authorization", auth_header.as_str()),
                ("accept", "application/json"),
            ];
            client.http.request("GET", &validated_location, &hdrs, None)
        } else {
            let hdrs = [("accept", "application/json")];
            client.http.request("GET", &validated_location, &hdrs, None)
        }
        .map_err(|e| {
            CanvasError::Transport(redact_with_extra(
                &e,
                client.redact_list,
                Some(client.token),
            ))
        })?;

        if step3_resp.body.len() > MAX_RESPONSE_BYTES {
            return Err(CanvasError::Decode(
                "upload confirmation response too large",
            ));
        }
        if !(200..300).contains(&step3_resp.status) {
            return Err(CanvasError::UploadHttp(step3_resp.status));
        }
        return serde_json::from_slice(&step3_resp.body)
            .map_err(|_| CanvasError::Decode("invalid upload confirmation JSON"));
    }

    if !(200..300).contains(&step2_resp.status) {
        return Err(CanvasError::UploadHttp(step2_resp.status));
    }
    serde_json::from_slice(&step2_resp.body)
        .map_err(|_| CanvasError::Decode("invalid upload response JSON"))
}
