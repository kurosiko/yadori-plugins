use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, redact_secrets};

pub const DEFAULT_BASE_URL: &str = "https://classroom.googleapis.com";
pub const DEFAULT_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassroomError {
    InvalidConfig(&'static str),
    InvalidSite(String),
    NotConfigured(&'static str),
    Http {
        status: u16,
        api_status: Option<String>,
        message: Option<String>,
    },
    OAuth {
        error: String,
        description: Option<String>,
    },
    Transport(String),
    Decode,
}

impl ClassroomError {
    /// Google Classroom REST API validates OAuth2 bearer tokens before
    /// dispatching the RPC, so HTTP 401 is treated as pre-dispatch rejection
    /// (safe for single-retry token refresh on read and write tools). Non-401
    /// statuses must never trigger write-tool retries.
    pub fn auth_failure_kind(&self) -> AuthFailureKind {
        match self {
            Self::Http { status: 401, .. } => AuthFailureKind::PreDispatchTokenRejected,
            _ => AuthFailureKind::NotAuth,
        }
    }
}

impl fmt::Display for ClassroomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid Classroom configuration: {msg}"),
            Self::InvalidSite(msg) => write!(f, "invalid Classroom account selection: {msg}"),
            Self::NotConfigured(msg) => write!(f, "Classroom plugin not configured: {msg}"),
            Self::Http {
                status,
                api_status,
                message,
            } => {
                write!(f, "Google Classroom API returned HTTP {status}")?;
                if let Some(code) = api_status {
                    write!(f, " ({code})")?;
                }
                if let Some(msg) = message {
                    write!(f, ": {msg}")?;
                }
                Ok(())
            }
            Self::OAuth { error, description } => {
                write!(f, "OAuth2 token refresh failed ({error})")?;
                if let Some(desc) = description {
                    write!(f, ": {desc}")?;
                }
                Ok(())
            }
            Self::Transport(msg) => write!(f, "Classroom transport failed: {msg}"),
            Self::Decode => f.write_str("invalid Classroom JSON response"),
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

pub struct ApiRequest<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a [(String, String)],
    pub json_body: Option<&'a Value>,
}

#[derive(Debug, Deserialize)]
struct GoogleErrorEnvelope {
    error: Option<GoogleErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct GoogleErrorDetail {
    status: Option<String>,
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
    pub const ALL: [Self; 4] = [Self::Primary, Self::Site2, Self::Site3, Self::Site4];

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
                "classroom_access_token",
                "classroom_refresh_token",
                "classroom_client_id",
                "classroom_client_secret",
            ),
            Self::Site2 => (
                "site_2_classroom_access_token",
                "site_2_classroom_refresh_token",
                "site_2_classroom_client_id",
                "site_2_classroom_client_secret",
            ),
            Self::Site3 => (
                "site_3_classroom_access_token",
                "site_3_classroom_refresh_token",
                "site_3_classroom_client_id",
                "site_3_classroom_client_secret",
            ),
            Self::Site4 => (
                "site_4_classroom_access_token",
                "site_4_classroom_refresh_token",
                "site_4_classroom_client_id",
                "site_4_classroom_client_secret",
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
pub struct ClassroomCredentials {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

impl ClassroomCredentials {
    pub fn static_token(&self) -> Option<&str> {
        self.access_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn has_refresh_credentials(&self) -> bool {
        let has_refresh = self
            .refresh_token
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let has_client_id = self
            .client_id
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let has_client_secret = self
            .client_secret
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        has_refresh && has_client_id && has_client_secret
    }

    pub fn auth_mode(&self) -> &'static str {
        match (
            self.static_token().is_some(),
            self.has_refresh_credentials(),
        ) {
            (true, true) => "access_token+refresh_token",
            (true, false) => "access_token",
            (false, true) => "refresh_token",
            (false, false) => "unconfigured",
        }
    }

    fn redaction_targets<'a>(&'a self, active_token: Option<&'a str>) -> Vec<&'a str> {
        let mut secrets = Vec::with_capacity(4);
        if let Some(tok) = active_token.map(str::trim).filter(|s| !s.is_empty()) {
            secrets.push(tok);
        }
        for opt in [&self.access_token, &self.refresh_token, &self.client_secret] {
            if let Some(val) = opt.as_deref().map(str::trim).filter(|s| !s.is_empty())
                && !secrets.contains(&val)
            {
                secrets.push(val);
            }
        }
        secrets
    }
}

pub fn redact_with_creds(
    message: &str,
    active_token: Option<&str>,
    creds: &ClassroomCredentials,
) -> String {
    let targets = creds.redaction_targets(active_token);
    redact_secrets(message, &targets)
}

pub fn validate_https_url(
    raw: &str,
    invalid_scheme: &'static str,
    invalid_chars: &'static str,
    empty_host: &'static str,
) -> Result<String, ClassroomError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or(ClassroomError::InvalidConfig(invalid_scheme))?;
    if trimmed.chars().any(char::is_whitespace)
        || rest.contains('@')
        || rest.contains('?')
        || rest.contains('#')
    {
        return Err(ClassroomError::InvalidConfig(invalid_chars));
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host = if let Some(ipv6) = authority.strip_prefix('[') {
        ipv6.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if authority.is_empty() || host.is_empty() {
        return Err(ClassroomError::InvalidConfig(empty_host));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone)]
pub struct ClassroomSiteConfig {
    pub base_url: String,
    pub token_url: String,
}

impl Default for ClassroomSiteConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            token_url: DEFAULT_TOKEN_URL.to_string(),
        }
    }
}

impl ClassroomSiteConfig {
    pub fn normalized_base_url(&self) -> Result<String, ClassroomError> {
        validate_https_url(
            &self.base_url,
            "base_url must use https:// scheme",
            "base_url must not contain credentials, query, fragment, or whitespace",
            "base_url host is empty",
        )
    }

    pub fn normalized_token_url(&self) -> Result<String, ClassroomError> {
        validate_https_url(
            &self.token_url,
            "token_url must use https:// scheme",
            "token_url must not contain credentials, query, fragment, or whitespace",
            "token_url host is empty",
        )
    }

    pub fn host(&self) -> Result<String, ClassroomError> {
        let normalized = self.normalized_base_url()?;
        let rest = normalized
            .strip_prefix("https://")
            .ok_or(ClassroomError::InvalidConfig(
                "base_url must use https:// scheme",
            ))?;
        let authority = rest.split('/').next().unwrap_or("");
        let host = if let Some(ipv6) = authority.strip_prefix('[') {
            ipv6.split(']').next().unwrap_or(authority)
        } else {
            authority.split(':').next().unwrap_or(authority)
        };
        if host.is_empty() {
            return Err(ClassroomError::InvalidConfig("base_url host is empty"));
        }
        Ok(host.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SiteEntryConfig {
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub account_email: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub token_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClassroomMultiConfig {
    #[serde(default)]
    pub default_site: Option<String>,
    #[serde(default)]
    pub site_label: Option<String>,
    #[serde(default)]
    pub account_email: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub token_url: Option<String>,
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
    pub account_email: Option<String>,
    pub config: ClassroomSiteConfig,
}

impl ResolvedSite {
    pub fn host(&self) -> Result<String, ClassroomError> {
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

impl ClassroomMultiConfig {
    pub fn configured_sites(&self) -> Result<Vec<ResolvedSite>, ClassroomError> {
        let mut sites = Vec::new();
        let mut seen_aliases = BTreeSet::new();

        let mut push_entry = |slot: SiteSlot,
                              alias: Option<String>,
                              account_email: Option<String>,
                              base_url: Option<String>,
                              token_url: Option<String>|
         -> Result<(), ClassroomError> {
            let config = ClassroomSiteConfig {
                base_url: clean_opt(&base_url).unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
                token_url: clean_opt(&token_url).unwrap_or_else(|| DEFAULT_TOKEN_URL.to_string()),
            };
            config.normalized_base_url()?;
            config.normalized_token_url()?;

            let clean_alias = clean_opt(&alias);
            if let Some(ref a) = clean_alias {
                let lower = a.to_ascii_lowercase();
                if SiteSlot::is_reserved_name(&lower) && !slot.matches_selector(&lower) {
                    return Err(ClassroomError::InvalidConfig(
                        "site alias must not collide with another slot name",
                    ));
                }
                if !seen_aliases.insert(lower) {
                    return Err(ClassroomError::InvalidConfig(
                        "duplicate site alias across configured Classroom accounts",
                    ));
                }
            }

            sites.push(ResolvedSite {
                slot,
                alias: clean_alias,
                account_email: clean_opt(&account_email),
                config,
            });
            Ok(())
        };

        // Primary is always active, defaulting to official Google endpoints.
        push_entry(
            SiteSlot::Primary,
            self.site_label.clone(),
            self.account_email.clone(),
            self.base_url.clone(),
            self.token_url.clone(),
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
                    entry.account_email.clone(),
                    entry.base_url.clone(),
                    entry.token_url.clone(),
                )?;
            }
        }

        Ok(sites)
    }

    pub fn resolve_site(&self, requested: Option<&str>) -> Result<ResolvedSite, ClassroomError> {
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
        Err(ClassroomError::InvalidSite(format!(
            "unknown account; available: {}",
            available.join(", ")
        )))
    }

    pub fn default_site_identifier(&self) -> Result<String, ClassroomError> {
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

pub fn build_query_string(params: &[(String, String)]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let mut out = String::from("?");
    for (idx, (k, v)) in params.iter().enumerate() {
        if idx > 0 {
            out.push('&');
        }
        percent_encode_into(k, &mut out);
        out.push('=');
        percent_encode_into(v, &mut out);
    }
    out
}

pub fn refresh_access_token(
    config: &ClassroomSiteConfig,
    creds: &ClassroomCredentials,
    http: &dyn HttpClient,
) -> Result<String, ClassroomError> {
    let refresh_token = creds
        .refresh_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let client_id = creds
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let client_secret = creds
        .client_secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (Some(refresh_token), Some(client_id), Some(client_secret)) =
        (refresh_token, client_id, client_secret)
    else {
        return Err(ClassroomError::NotConfigured(
            "secret 'classroom_access_token' (or refresh_token, client_id, and client_secret for this account) is required",
        ));
    };

    let token_url = config.normalized_token_url()?;
    let encoded = encode_form(&[
        ("grant_type".to_string(), "refresh_token".to_string()),
        ("refresh_token".to_string(), refresh_token.to_string()),
        ("client_id".to_string(), client_id.to_string()),
        ("client_secret".to_string(), client_secret.to_string()),
    ]);
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "application/json"),
    ];
    let resp = http
        .request("POST", &token_url, &headers, Some(encoded.as_bytes()))
        .map_err(|e| ClassroomError::Transport(redact_with_creds(&e, None, creds)))?;

    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(ClassroomError::Decode);
    }
    if !(200..300).contains(&resp.status) {
        if let Ok(parsed) = serde_json::from_slice::<OAuthTokenResponse>(&resp.body)
            && let Some(err) = parsed.error.filter(|s| !s.trim().is_empty())
        {
            return Err(ClassroomError::OAuth {
                error: redact_with_creds(&err, None, creds),
                description: parsed
                    .error_description
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| redact_with_creds(&s, None, creds)),
            });
        }
        return Err(ClassroomError::Http {
            status: resp.status,
            api_status: None,
            message: None,
        });
    }

    let parsed: OAuthTokenResponse =
        serde_json::from_slice(&resp.body).map_err(|_| ClassroomError::Decode)?;
    if let Some(tok) = parsed.access_token.filter(|t| !t.trim().is_empty()) {
        return Ok(tok.trim().to_string());
    }
    if let Some(err) = parsed.error.filter(|s| !s.trim().is_empty()) {
        return Err(ClassroomError::OAuth {
            error: redact_with_creds(&err, None, creds),
            description: parsed
                .error_description
                .filter(|s| !s.trim().is_empty())
                .map(|s| redact_with_creds(&s, None, creds)),
        });
    }
    Err(ClassroomError::Decode)
}

pub fn call_api(
    config: &ClassroomSiteConfig,
    token: &str,
    creds: &ClassroomCredentials,
    req: ApiRequest<'_>,
    http: &dyn HttpClient,
) -> Result<Value, ClassroomError> {
    let base = config.normalized_base_url()?;
    let query = build_query_string(req.query);
    let url = format!("{base}{}{query}", req.path);

    let auth_header = format!("Bearer {token}");
    let mut headers = vec![
        ("authorization", auth_header.as_str()),
        ("accept", "application/json"),
    ];
    let body_bytes = match req.json_body {
        Some(value) => {
            headers.push(("content-type", "application/json"));
            Some(serde_json::to_vec(value).map_err(|_| ClassroomError::Decode)?)
        }
        None => None,
    };

    let resp = http
        .request(req.method, &url, &headers, body_bytes.as_deref())
        .map_err(|e| ClassroomError::Transport(redact_with_creds(&e, Some(token), creds)))?;

    if resp.body.len() > MAX_RESPONSE_BYTES {
        return Err(ClassroomError::Decode);
    }
    if !(200..300).contains(&resp.status) {
        let (api_status, message) = serde_json::from_slice::<GoogleErrorEnvelope>(&resp.body)
            .ok()
            .and_then(|env| env.error)
            .map(|detail| {
                let st = detail
                    .status
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| redact_with_creds(&s, Some(token), creds));
                let msg = detail
                    .message
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| redact_with_creds(&s, Some(token), creds));
                (st, msg)
            })
            .unwrap_or((None, None));
        return Err(ClassroomError::Http {
            status: resp.status,
            api_status,
            message,
        });
    }
    if resp.body.trim_ascii().is_empty() {
        return Ok(json!({ "ok": true }));
    }
    serde_json::from_slice::<Value>(&resp.body).map_err(|_| ClassroomError::Decode)
}
