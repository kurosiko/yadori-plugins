use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, redact_secrets};

pub const DEFAULT_BASE_URL: &str = "https://graph.microsoft.com";
pub const DEFAULT_AUTH_BASE_URL: &str = "https://login.microsoftonline.com";
pub const DEFAULT_TENANT_ID: &str = "common";
pub const DEFAULT_SCOPE: &str = "https://graph.microsoft.com/.default";
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ERROR_MESSAGE_CHARS: usize = 240;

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
pub enum TeamsEduError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    NotConfigured(&'static str),
    Unauthorized {
        code: Option<String>,
        message: Option<String>,
    },
    Http {
        status: u16,
        code: Option<String>,
        message: Option<String>,
    },
    OAuth {
        status: Option<u16>,
        code: String,
        description: Option<String>,
    },
    Transport(String),
    Decode,
}

impl TeamsEduError {
    pub fn auth_failure_kind(&self) -> AuthFailureKind {
        match self {
            // Microsoft Graph returns HTTP 401 before executing the operation.
            Self::Unauthorized { .. } => AuthFailureKind::PreDispatchTokenRejected,
            _ => AuthFailureKind::NotAuth,
        }
    }
}

impl fmt::Display for TeamsEduError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Security invariant: never include raw bodies, request URLs, or unredacted secrets.
        match self {
            Self::InvalidConfig(msg) => {
                write!(f, "invalid Teams for Education configuration: {msg}")
            }
            Self::InvalidSite(msg) => write!(f, "invalid account selection: {msg}"),
            Self::NotConfigured(msg) => {
                write!(f, "Teams for Education plugin not configured: {msg}")
            }
            Self::Unauthorized { code, message } => {
                write!(f, "Teams for Education rejected authorization (HTTP 401)")?;
                write_error_detail(f, code.as_deref(), message.as_deref())
            }
            Self::Http {
                status,
                code,
                message,
            } => {
                write!(f, "Teams for Education returned HTTP {status}")?;
                write_error_detail(f, code.as_deref(), message.as_deref())
            }
            Self::OAuth {
                status,
                code,
                description,
            } => {
                match status {
                    Some(s) => write!(f, "OAuth2 token refresh failed (HTTP {s}: {code})")?,
                    None => write!(f, "OAuth2 token refresh failed ({code})")?,
                }
                if let Some(desc) = description.as_deref().filter(|s| !s.is_empty()) {
                    write!(f, ": {desc}")?;
                }
                Ok(())
            }
            Self::Transport(msg) => write!(f, "Teams for Education transport failed: {msg}"),
            Self::Decode => f.write_str("invalid Teams for Education JSON response"),
        }
    }
}

fn write_error_detail(
    f: &mut fmt::Formatter<'_>,
    code: Option<&str>,
    message: Option<&str>,
) -> fmt::Result {
    match (
        code.filter(|s| !s.is_empty()),
        message.filter(|s| !s.is_empty()),
    ) {
        (Some(c), Some(m)) => write!(f, " [{c}]: {m}"),
        (Some(c), None) => write!(f, " [{c}]"),
        (None, Some(m)) => write!(f, ": {m}"),
        (None, None) => Ok(()),
    }
}

#[derive(Debug, Deserialize)]
struct GraphErrorEnvelope {
    error: Option<GraphErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct GraphErrorDetail {
    code: Option<String>,
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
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
                "teams_access_token",
                "teams_refresh_token",
                "teams_client_id",
                "teams_client_secret",
            ),
            Self::Site2 => (
                "site_2_teams_access_token",
                "site_2_teams_refresh_token",
                "site_2_teams_client_id",
                "site_2_teams_client_secret",
            ),
            Self::Site3 => (
                "site_3_teams_access_token",
                "site_3_teams_refresh_token",
                "site_3_teams_client_id",
                "site_3_teams_client_secret",
            ),
            Self::Site4 => (
                "site_4_teams_access_token",
                "site_4_teams_refresh_token",
                "site_4_teams_client_id",
                "site_4_teams_client_secret",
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
pub struct TeamsEduCredentials {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

fn clean_opt(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

impl TeamsEduCredentials {
    pub fn static_access_token(&self) -> Option<&str> {
        clean_opt(&self.access_token)
    }

    pub fn refresh_token_value(&self) -> Option<&str> {
        clean_opt(&self.refresh_token)
    }

    pub fn client_id_value(&self) -> Option<&str> {
        clean_opt(&self.client_id)
    }

    pub fn client_secret_value(&self) -> Option<&str> {
        clean_opt(&self.client_secret)
    }

    pub fn has_refresh_credentials(&self) -> bool {
        self.refresh_token_value().is_some() && self.client_id_value().is_some()
    }

    pub fn auth_mode(&self) -> &'static str {
        match (
            self.static_access_token().is_some(),
            self.has_refresh_credentials(),
        ) {
            (true, true) => "access_token+refresh_token",
            (true, false) => "access_token",
            (false, true) => "refresh_token",
            (false, false) => "unconfigured",
        }
    }

    pub fn redact(&self, message: &str, active_token: Option<&str>) -> String {
        let mut secrets = Vec::with_capacity(4);
        if let Some(s) = self.static_access_token() {
            secrets.push(s);
        }
        if let Some(s) = self.refresh_token_value() {
            secrets.push(s);
        }
        if let Some(s) = self.client_secret_value() {
            secrets.push(s);
        }
        if let Some(s) = active_token.map(str::trim).filter(|s| !s.is_empty()) {
            secrets.push(s);
        }
        let redacted = redact_secrets(message, &secrets);
        truncate_chars(&redacted, MAX_ERROR_MESSAGE_CHARS)
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    let mut out: String = input.chars().take(max_chars).collect();
    out.push_str("...");
    out
}

fn validate_https_url(
    raw: &str,
    scheme_err: &'static str,
    chars_err: &'static str,
    host_err: &'static str,
) -> Result<String, TeamsEduError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or(TeamsEduError::InvalidConfig(scheme_err))?;
    if trimmed.chars().any(char::is_whitespace)
        || rest.contains('@')
        || rest.contains('?')
        || rest.contains('#')
    {
        return Err(TeamsEduError::InvalidConfig(chars_err));
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err(TeamsEduError::InvalidConfig(host_err));
    }
    extract_host_from_authority(authority, host_err)?;
    Ok(trimmed.to_string())
}

fn extract_host_from_authority(
    authority: &str,
    host_err: &'static str,
) -> Result<String, TeamsEduError> {
    let host = if let Some(ipv6) = authority.strip_prefix('[') {
        ipv6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(TeamsEduError::InvalidConfig(host_err));
    }
    Ok(host.to_ascii_lowercase())
}

pub fn validate_tenant_id(raw: &str) -> Result<String, TeamsEduError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TeamsEduError::InvalidConfig("tenant_id must not be empty"));
    }
    if trimmed == "."
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
        || trimmed.contains('%')
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(TeamsEduError::InvalidConfig(
            "tenant_id must not contain path separators, '..', query, fragment, or whitespace",
        ));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct TeamsEduConfig {
    #[serde(default = "default_tenant_id")]
    pub tenant_id: String,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default = "default_auth_base_url")]
    pub auth_base_url: String,
}

fn default_tenant_id() -> String {
    DEFAULT_TENANT_ID.to_string()
}

fn default_base_url() -> String {
    DEFAULT_BASE_URL.to_string()
}

fn default_auth_base_url() -> String {
    DEFAULT_AUTH_BASE_URL.to_string()
}

impl Default for TeamsEduConfig {
    fn default() -> Self {
        Self {
            tenant_id: default_tenant_id(),
            base_url: default_base_url(),
            auth_base_url: default_auth_base_url(),
        }
    }
}

impl TeamsEduConfig {
    pub fn normalized_tenant_id(&self) -> Result<String, TeamsEduError> {
        validate_tenant_id(&self.tenant_id)
    }

    pub fn normalized_base_url(&self) -> Result<String, TeamsEduError> {
        validate_https_url(
            &self.base_url,
            "base_url must use https:// scheme",
            "base_url must not contain credentials, query, fragment, or whitespace",
            "base_url host is empty",
        )
    }

    pub fn normalized_auth_base_url(&self) -> Result<String, TeamsEduError> {
        validate_https_url(
            &self.auth_base_url,
            "auth_base_url must use https:// scheme",
            "auth_base_url must not contain credentials, query, fragment, or whitespace",
            "auth_base_url host is empty",
        )
    }

    pub fn host(&self) -> Result<String, TeamsEduError> {
        let normalized = self.normalized_base_url()?;
        let rest = normalized
            .strip_prefix("https://")
            .ok_or(TeamsEduError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        extract_host_from_authority(authority, "base_url host is empty")
    }

    pub fn auth_host(&self) -> Result<String, TeamsEduError> {
        let normalized = self.normalized_auth_base_url()?;
        let rest = normalized
            .strip_prefix("https://")
            .ok_or(TeamsEduError::InvalidConfig(
                "auth_base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        extract_host_from_authority(authority, "auth_base_url host is empty")
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SiteEntryConfig {
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub auth_base_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TeamsEduMultiConfig {
    #[serde(default)]
    pub default_site: Option<String>,
    #[serde(default)]
    pub site_label: Option<String>,
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub auth_base_url: Option<String>,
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
    pub config: TeamsEduConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, TeamsEduError> {
        self.config.host()
    }

    pub fn auth_host(&self) -> Result<String, TeamsEduError> {
        self.config.auth_host()
    }

    pub fn identifier(&self) -> &str {
        self.alias
            .as_deref()
            .unwrap_or_else(|| self.slot.slot_name())
    }
}

fn clean_opt_owned(value: &Option<String>) -> Option<String> {
    clean_opt(value).map(str::to_string)
}

impl TeamsEduMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, TeamsEduError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry = |slot: SiteSlot,
                              alias: Option<String>,
                              tenant_id: Option<String>,
                              base_url: Option<String>,
                              auth_base_url: Option<String>|
         -> Result<(), TeamsEduError> {
            let config = TeamsEduConfig {
                tenant_id: clean_opt_owned(&tenant_id).unwrap_or_else(default_tenant_id),
                base_url: clean_opt_owned(&base_url).unwrap_or_else(default_base_url),
                auth_base_url: clean_opt_owned(&auth_base_url)
                    .unwrap_or_else(default_auth_base_url),
            };
            config.normalized_tenant_id()?;
            config.normalized_base_url()?;
            config.normalized_auth_base_url()?;

            let clean_alias = clean_opt_owned(&alias);
            if let Some(ref a) = clean_alias {
                let lower = a.to_ascii_lowercase();
                if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                    return Err(TeamsEduError::InvalidConfig(
                        "site alias must not collide with another slot name",
                    ));
                }
                if !seen_aliases.insert(lower) {
                    return Err(TeamsEduError::InvalidConfig(
                        "duplicate site alias across configured accounts",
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

        // Primary is always enabled, defaulting to official Microsoft endpoints even for `{}`.
        push_entry(
            SiteSlot::Primary,
            self.site_label.clone(),
            self.tenant_id.clone(),
            self.base_url.clone(),
            self.auth_base_url.clone(),
        )?;

        for (slot, entry_opt) in [
            (SiteSlot::Site2, &self.site_2),
            (SiteSlot::Site3, &self.site_3),
            (SiteSlot::Site4, &self.site_4),
        ] {
            if let Some(entry) = entry_opt {
                push_entry(
                    slot,
                    entry.alias.clone(),
                    entry.tenant_id.clone(),
                    entry.base_url.clone(),
                    entry.auth_base_url.clone(),
                )?;
            }
        }

        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, TeamsEduError> {
        let sites = self.configured_sites()?;
        let selector = requested
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| clean_opt(&self.default_site));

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
        Err(TeamsEduError::InvalidSite(format!(
            "unknown account; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, TeamsEduError> {
        Ok(self.resolve_site(None)?.identifier().to_string())
    }
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    percent_encode_into(input, false, &mut out);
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
        percent_encode_into(k, false, &mut out);
        out.push('=');
        percent_encode_into(v, false, &mut out);
    }
    out
}

pub fn build_query_string(params: &[(String, String)]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let mut out = String::from("?");
    for (idx, (k, v)) in params.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        percent_encode_into(k, true, &mut out);
        out.push('=');
        percent_encode_into(v, false, &mut out);
    }
    out
}

fn percent_encode_into(input: &str, allow_dollar: bool, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b'$' if allow_dollar => out.push('$'),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
}

pub fn refresh_access_token(
    config: &TeamsEduConfig,
    creds: &TeamsEduCredentials,
    http: &dyn HttpClient,
) -> Result<String, TeamsEduError> {
    let (Some(refresh_token), Some(client_id)) =
        (creds.refresh_token_value(), creds.client_id_value())
    else {
        return Err(TeamsEduError::NotConfigured(
            "secret 'teams_access_token' (or both refresh_token and client_id for this account) is required",
        ));
    };

    let auth_base = config.normalized_auth_base_url()?;
    let tenant_id = config.normalized_tenant_id()?;
    let url = format!(
        "{auth_base}/{}/oauth2/v2.0/token",
        encode_path_segment(&tenant_id)
    );

    let mut form = vec![
        ("grant_type".to_string(), "refresh_token".to_string()),
        ("client_id".to_string(), client_id.to_string()),
        ("refresh_token".to_string(), refresh_token.to_string()),
        ("scope".to_string(), DEFAULT_SCOPE.to_string()),
    ];
    if let Some(secret) = creds.client_secret_value() {
        form.push(("client_secret".to_string(), secret.to_string()));
    }
    let encoded = encode_form(&form);
    let headers = [("content-type", "application/x-www-form-urlencoded")];

    let resp = http
        .request("POST", &url, &headers, Some(encoded.as_bytes()))
        .map_err(|e| TeamsEduError::Transport(creds.redact(&e, None)))?;
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(TeamsEduError::Decode);
    }

    if !(200..300).contains(&resp.status) {
        let parsed = serde_json::from_slice::<OAuthTokenResponse>(&resp.body).ok();
        let code = parsed
            .as_ref()
            .and_then(|p| p.error.as_deref())
            .map(|c| creds.redact(c, None))
            .unwrap_or_else(|| "oauth_error".to_string());
        let description = parsed
            .as_ref()
            .and_then(|p| p.error_description.as_deref())
            .map(|d| creds.redact(d, None));
        return Err(TeamsEduError::OAuth {
            status: Some(resp.status),
            code,
            description,
        });
    }

    let parsed: OAuthTokenResponse =
        serde_json::from_slice(&resp.body).map_err(|_| TeamsEduError::Decode)?;
    if let Some(token) = parsed.access_token.filter(|t| !t.trim().is_empty()) {
        return Ok(token);
    }
    if let Some(code) = parsed.error {
        let redacted_code = creds.redact(&code, None);
        let description = parsed
            .error_description
            .as_deref()
            .map(|d| creds.redact(d, None));
        return Err(TeamsEduError::OAuth {
            status: None,
            code: redacted_code,
            description,
        });
    }
    Err(TeamsEduError::Decode)
}

pub fn resolve_access_token(
    config: &TeamsEduConfig,
    creds: &TeamsEduCredentials,
    http: &dyn HttpClient,
) -> Result<String, TeamsEduError> {
    if let Some(tok) = creds.static_access_token() {
        return Ok(tok.to_string());
    }
    refresh_access_token(config, creds, http)
}

#[allow(clippy::too_many_arguments)]
pub fn graph_request(
    config: &TeamsEduConfig,
    creds: &TeamsEduCredentials,
    token: &str,
    method: &str,
    path: &str,
    query: &[(String, String)],
    body: Option<&Value>,
    extra_headers: &[(&str, &str)],
    http: &dyn HttpClient,
) -> Result<Value, TeamsEduError> {
    let base = config.normalized_base_url()?;
    let qs = build_query_string(query);
    let url = format!("{base}/v1.0{path}{qs}");

    let auth_header = format!("Bearer {token}");
    let mut headers: Vec<(&str, &str)> = Vec::with_capacity(3 + extra_headers.len());
    headers.push(("authorization", &auth_header));
    headers.push(("accept", "application/json"));

    let payload = match body {
        Some(value) => {
            headers.push(("content-type", "application/json"));
            Some(serde_json::to_vec(value).map_err(|_| TeamsEduError::Decode)?)
        }
        None => None,
    };
    headers.extend_from_slice(extra_headers);

    let resp = http
        .request(method, &url, &headers, payload.as_deref())
        .map_err(|e| TeamsEduError::Transport(creds.redact(&e, Some(token))))?;
    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(TeamsEduError::Decode);
    }

    if resp.status == 401 {
        let (code, message) = parse_graph_error(&resp.body, creds, token);
        return Err(TeamsEduError::Unauthorized { code, message });
    }
    if !(200..300).contains(&resp.status) {
        let (code, message) = parse_graph_error(&resp.body, creds, token);
        return Err(TeamsEduError::Http {
            status: resp.status,
            code,
            message,
        });
    }

    if resp.body.is_empty() || resp.body.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({ "ok": true, "status": resp.status }));
    }
    serde_json::from_slice::<Value>(&resp.body).map_err(|_| TeamsEduError::Decode)
}

fn parse_graph_error(
    body: &[u8],
    creds: &TeamsEduCredentials,
    active_token: &str,
) -> (Option<String>, Option<String>) {
    let Ok(envelope) = serde_json::from_slice::<GraphErrorEnvelope>(body) else {
        return (None, None);
    };
    let Some(detail) = envelope.error else {
        return (None, None);
    };
    let code = detail
        .code
        .as_deref()
        .map(|s| creds.redact(s, Some(active_token)))
        .filter(|s| !s.is_empty());
    let message = detail
        .message
        .as_deref()
        .map(|s| creds.redact(s, Some(active_token)))
        .filter(|s| !s.is_empty());
    (code, message)
}
