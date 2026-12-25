use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::sakai::{
    HttpClient, MultipartFile, SakaiConfig, SakaiCredentials, SakaiError, SakaiMultiConfig,
    SiteSlot, build_multipart_form_data, decode_base64, encode_path_segment, login_session,
    request_json,
};

fn read_annotations(open_world: bool) -> ToolAnnotations {
    ToolAnnotations {
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world,
    }
}

fn write_annotations(destructive: bool) -> ToolAnnotations {
    ToolAnnotations {
        read_only: false,
        destructive,
        idempotent: false,
        open_world: true,
    }
}

fn with_site_prop(mut schema: Value) -> Value {
    if let Some(props) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        props.insert(
            "site".to_string(),
            json!({
                "type": "string",
                "description": "Target Sakai site alias or slot from list_sites; defaults to default_site."
            }),
        );
    }
    schema
}

fn tool_def(
    name: &str,
    title: &str,
    description: &str,
    input_schema: Value,
    annotations: ToolAnnotations,
) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        title: Some(title.to_string()),
        description: description.to_string(),
        input_schema: input_schema.to_string(),
        output_schema: None,
        annotations,
    }
}

pub fn list_tools() -> Vec<ToolDef> {
    let empty_obj = json!({ "type": "object", "properties": {} });
    vec![
        // --- 16 read tools (default_policy: allow) ---
        tool_def(
            "list_sites",
            "登録済みサイトの一覧",
            "Lists configured Sakai site slots, aliases, hosts, default marker, and auth mode without exposing secrets or URL paths.",
            empty_obj.clone(),
            read_annotations(false),
        ),
        tool_def(
            "get_session_info",
            "セッション情報の確認",
            "Fetches the current authenticated Sakai session metadata via /direct/session/current.json.",
            with_site_prop(empty_obj),
            read_annotations(true),
        ),
        tool_def(
            "list_courses",
            "履修中の講義サイト一覧",
            "Lists Sakai course and project sites for the current user via /direct/site.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "minimum": 1 },
                    "start": { "type": "integer", "minimum": 0 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_course_detail",
            "講義サイトの詳細",
            "Fetches metadata for a specific Sakai site via /direct/site/{site_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "site_id": { "type": "string", "minLength": 1 } },
                "required": ["site_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_announcements",
            "お知らせ一覧",
            "Lists announcements across all user sites (/direct/announcement/user.json) or for a specific site (/direct/announcement/site/{site_id}.json).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "days": { "type": "integer", "minimum": 1 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_assignments",
            "課題一覧",
            "Lists assignments across user sites (/direct/assignment/my.json) or for a specific site (/direct/assignment/site/{site_id}.json).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_assignment_detail",
            "課題の詳細",
            "Fetches details of a specific Sakai assignment via /direct/assignment/item/{assignment_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "assignment_id": { "type": "string", "minLength": 1 } },
                "required": ["assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_assignment_submission",
            "課題の提出状況",
            "Fetches the current submission status for an assignment via /direct/assignment/submission/{assignment_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "assignment_id": { "type": "string", "minLength": 1 },
                    "user_id": { "type": "string" }
                },
                "required": ["assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_resources",
            "リソース（教材）一覧",
            "Lists resources (materials) for a specific site (/direct/content/site/{site_id}.json) or the user's workspace (/direct/content/my.json).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_grades",
            "成績の確認",
            "Fetches gradebook items and scores for a Sakai site via /direct/gradebook/site/{site_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "site_id": { "type": "string", "minLength": 1 } },
                "required": ["site_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_quizzes",
            "小テスト一覧",
            "Lists published Samigo quizzes/assessments for a Sakai site via /direct/sam_pub/context/{site_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "site_id": { "type": "string", "minLength": 1 } },
                "required": ["site_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_quiz_detail",
            "小テストの詳細",
            "Fetches metadata for a published Samigo quiz via /direct/sam_pub/{quiz_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "quiz_id": { "type": "string", "minLength": 1 } },
                "required": ["quiz_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_forums",
            "フォーラム一覧",
            "Lists discussion forums and topics for a Sakai site via /direct/forums/site/{site_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "site_id": { "type": "string", "minLength": 1 } },
                "required": ["site_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_forum_topic",
            "フォーラムトピックの詳細",
            "Fetches messages inside a forum topic via /direct/forums/topic/{topic_id}.json (or /direct/forums/site/{site_id}/forum/{forum_id}/topic/{topic_id}.json).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "topic_id": { "type": "string", "minLength": 1 },
                    "site_id": { "type": "string" },
                    "forum_id": { "type": "string" }
                },
                "required": ["topic_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_calendar_events",
            "カレンダー予定一覧",
            "Lists calendar events across user sites (/direct/calendar/my.json) or for a specific site (/direct/calendar/site/{site_id}.json).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string" },
                    "first_date": { "type": "string" },
                    "last_date": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_syllabus",
            "シラバス一覧",
            "Lists syllabus items for a Sakai site via /direct/syllabus/site/{site_id}.json.",
            with_site_prop(json!({
                "type": "object",
                "properties": { "site_id": { "type": "string", "minLength": 1 } },
                "required": ["site_id"]
            })),
            read_annotations(true),
        ),
        // --- 8 write tools (default_policy: ask) ---
        tool_def(
            "save_assignment_draft",
            "課題の下書きを保存",
            "Saves an assignment submission draft without finalizing.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "assignment_id": { "type": "string", "minLength": 1 },
                    "submission_id": { "type": "string" },
                    "submitted_text": { "type": "string" },
                    "attachments": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                },
                "required": ["assignment_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "submit_assignment",
            "課題を提出",
            "Finalizes and submits a Sakai assignment for grading.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "assignment_id": { "type": "string", "minLength": 1 },
                    "submission_id": { "type": "string" },
                    "submitted_text": { "type": "string" },
                    "attachments": {
                        "type": "array",
                        "items": { "type": "string" }
                    },
                    "accept_honor_pledge": { "type": "boolean", "default": true }
                },
                "required": ["assignment_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "upload_resource",
            "リソースファイルをアップロード",
            "Uploads a base64-encoded file to Sakai Resources via multipart/form-data POST /direct/content/new.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string", "minLength": 1 },
                    "filename": { "type": "string", "minLength": 1 },
                    "content_base64": { "type": "string" },
                    "path": { "type": "string", "default": "/" },
                    "content_type": { "type": "string", "default": "application/octet-stream" },
                    "description": { "type": "string" }
                },
                "required": ["site_id", "filename", "content_base64"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "post_forum_message",
            "フォーラムに投稿",
            "Posts a new message or reply to a Sakai forum topic via POST /direct/forums/message.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string", "minLength": 1 },
                    "forum_id": { "type": "string", "minLength": 1 },
                    "topic_id": { "type": "string", "minLength": 1 },
                    "title": { "type": "string", "minLength": 1 },
                    "body": { "type": "string", "minLength": 1 },
                    "reply_to_id": { "type": "string" }
                },
                "required": ["site_id", "forum_id", "topic_id", "title", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_announcement",
            "お知らせを作成",
            "Creates a new announcement in a Sakai site via POST /direct/announcement/new.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string", "minLength": 1 },
                    "title": { "type": "string", "minLength": 1 },
                    "body": { "type": "string", "minLength": 1 },
                    "access": { "type": "string", "default": "site" }
                },
                "required": ["site_id", "title", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_calendar_event",
            "カレンダー予定を作成",
            "Creates a calendar event in a Sakai site via POST /direct/calendar/new.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string", "minLength": 1 },
                    "title": { "type": "string", "minLength": 1 },
                    "start_time": { "type": "string", "minLength": 1 },
                    "duration_minutes": { "type": "integer", "minimum": 1, "default": 60 },
                    "description": { "type": "string" },
                    "location": { "type": "string" },
                    "event_type": { "type": "string", "default": "Academic Calendar" }
                },
                "required": ["site_id", "title", "start_time"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_site_note",
            "サイトメモを作成",
            "Creates a note attached to a Sakai site via POST /direct/site/{site_id}/note.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "site_id": { "type": "string", "minLength": 1 },
                    "title": { "type": "string", "minLength": 1 },
                    "body": { "type": "string", "minLength": 1 }
                },
                "required": ["site_id", "title", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "mark_announcement_read",
            "お知らせを既読にする",
            "Marks an announcement as read via POST /direct/announcement/{announcement_id}/read.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "announcement_id": { "type": "string", "minLength": 1 },
                    "site_id": { "type": "string" }
                },
                "required": ["announcement_id"]
            })),
            write_annotations(false),
        ),
    ]
}

pub fn map_sakai_error(err: SakaiError) -> ToolError {
    match err {
        SakaiError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        SakaiError::InvalidConfig(msg) => ToolError::InvalidInput(msg.to_string()),
        SakaiError::InvalidSite(msg) | SakaiError::InvalidInput(msg) => {
            ToolError::InvalidInput(msg)
        }
        other => ToolError::Upstream(other.to_string()),
    }
}

pub fn extract_site_arg(arguments: &str) -> Result<Option<String>, ToolError> {
    let trimmed = if arguments.trim().is_empty() {
        "{}"
    } else {
        arguments
    };
    let parsed: Value = serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))?;
    let Some(obj) = parsed.as_object() else {
        return Err(ToolError::InvalidInput(
            "arguments must be a JSON object".into(),
        ));
    };
    match obj.get("site") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let clean = s.trim();
            if clean.is_empty() {
                Ok(None)
            } else {
                Ok(Some(clean.to_string()))
            }
        }
        Some(_) => Err(ToolError::InvalidInput(
            "argument 'site' must be a string".into(),
        )),
    }
}

/// Returns sanitized site metadata without cookies, usernames, passwords, or URL paths.
pub fn list_sites_result(
    config: &SakaiMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> SakaiCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config.configured_sites().map_err(map_sakai_error)?;
    let default_slot = config.resolve_site(None).map_err(map_sakai_error)?.slot;
    let default_id = config.default_site_identifier().map_err(map_sakai_error)?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(map_sakai_error)?;
        let creds = creds_for_slot(site.slot);
        entries.push(json!({
            "slot": site.slot.slot_name(),
            "alias": site.alias,
            "host": host,
            "is_default": site.slot == default_slot,
            "auth_mode": creds.auth_mode(),
        }));
    }
    Ok(text_result(
        json!({
            "default_site": default_id,
            "sites": entries,
        })
        .to_string(),
    ))
}

pub fn dispatch_multi_site_tool(
    name: &str,
    arguments: &str,
    config: &SakaiMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> SakaiCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(map_sakai_error)?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn non_empty_id(value: &str, field: &str) -> Result<String, DispatchError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
            "argument '{field}' must not be empty"
        ))));
    }
    Ok(encode_path_segment(trimmed))
}

fn clean_non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

enum DispatchError {
    Tool(ToolError),
    Sakai(SakaiError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<SakaiError> for DispatchError {
    fn from(err: SakaiError) -> Self {
        Self::Sakai(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::Sakai(err) => map_sakai_error(err),
        }
    }
}

fn is_read_only_tool(name: &str) -> bool {
    list_tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.annotations.read_only)
}

pub fn dispatch_tool(
    name: &str,
    arguments: &str,
    config: &SakaiConfig,
    creds: &SakaiCredentials,
    cookie_header: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    dispatch_tool_raw(name, arguments, config, creds, cookie_header, http)
        .map_err(DispatchError::into_tool_error)
}

/// Dispatches a tool using the site's session cookie when configured, falling back
/// once to `POST /direct/session` on HTTP 401/403 when username/password credentials
/// are available. Non-auth errors never retry.
pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &SakaiConfig,
    creds: &SakaiCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    let static_cookie = creds.normalized_cookie_header().map_err(map_sakai_error)?;
    let token_creds = TokenCredentials::new(static_cookie, creds.has_password_credentials());
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |cookie| dispatch_tool_raw(name, arguments, config, creds, cookie, http),
        |err| match err {
            DispatchError::Sakai(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || login_session(config, creds, http).map_err(DispatchError::Sakai),
    )
    .map_err(DispatchError::into_tool_error)
}

fn dispatch_json(
    config: &SakaiConfig,
    creds: &SakaiCredentials,
    cookie_header: &str,
    method: &str,
    path: &str,
    payload: &Value,
    http: &dyn HttpClient,
) -> Result<Value, SakaiError> {
    let bytes = serde_json::to_vec(payload)
        .map_err(|e| SakaiError::InvalidInput(format!("failed to encode JSON payload: {e}")))?;
    request_json(
        config,
        creds,
        cookie_header,
        method,
        path,
        &[],
        Some("application/json"),
        Some(&bytes),
        http,
    )
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &SakaiConfig,
    creds: &SakaiCredentials,
    cookie_header: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let value = match name {
        "get_session_info" => request_json(
            config,
            creds,
            cookie_header,
            "GET",
            "/direct/session/current.json",
            &[],
            None,
            None,
            http,
        )?,
        "list_courses" => {
            #[derive(Deserialize)]
            struct Args {
                limit: Option<u64>,
                start: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            if let Some(limit) = args.limit {
                query.push(("_limit".into(), limit.to_string()));
            }
            if let Some(start) = args.start {
                query.push(("_start".into(), start.to_string()));
            }
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                "/direct/site.json",
                &query,
                None,
                None,
                http,
            )?
        }
        "get_course_detail" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/site/{}.json",
                non_empty_id(&args.site_id, "site_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "list_announcements" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: Option<String>,
                limit: Option<u64>,
                days: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let path = match clean_non_empty(&args.site_id) {
                Some(site_id) => {
                    format!(
                        "/direct/announcement/site/{}.json",
                        encode_path_segment(site_id)
                    )
                }
                None => "/direct/announcement/user.json".to_string(),
            };
            let mut query = Vec::new();
            if let Some(limit) = args.limit {
                query.push(("n".into(), limit.to_string()));
            }
            if let Some(days) = args.days {
                query.push(("d".into(), days.to_string()));
            }
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &query,
                None,
                None,
                http,
            )?
        }
        "list_assignments" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = match clean_non_empty(&args.site_id) {
                Some(site_id) => {
                    format!(
                        "/direct/assignment/site/{}.json",
                        encode_path_segment(site_id)
                    )
                }
                None => "/direct/assignment/my.json".to_string(),
            };
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "get_assignment_detail" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/assignment/item/{}.json",
                non_empty_id(&args.assignment_id, "assignment_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "get_assignment_submission" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: String,
                user_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/assignment/submission/{}.json",
                non_empty_id(&args.assignment_id, "assignment_id")?
            );
            let mut query = Vec::new();
            if let Some(user_id) = clean_non_empty(&args.user_id) {
                query.push(("userId".into(), user_id.to_string()));
            }
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &query,
                None,
                None,
                http,
            )?
        }
        "list_resources" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = match clean_non_empty(&args.site_id) {
                Some(site_id) => {
                    format!("/direct/content/site/{}.json", encode_path_segment(site_id))
                }
                None => "/direct/content/my.json".to_string(),
            };
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "get_grades" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/gradebook/site/{}.json",
                non_empty_id(&args.site_id, "site_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "list_quizzes" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/sam_pub/context/{}.json",
                non_empty_id(&args.site_id, "site_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "get_quiz_detail" => {
            #[derive(Deserialize)]
            struct Args {
                quiz_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/sam_pub/{}.json",
                non_empty_id(&args.quiz_id, "quiz_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "list_forums" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/forums/site/{}.json",
                non_empty_id(&args.site_id, "site_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "get_forum_topic" => {
            #[derive(Deserialize)]
            struct Args {
                topic_id: String,
                site_id: Option<String>,
                forum_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let topic_seg = non_empty_id(&args.topic_id, "topic_id")?;
            let path = match (
                clean_non_empty(&args.site_id),
                clean_non_empty(&args.forum_id),
            ) {
                (Some(site_id), Some(forum_id)) => format!(
                    "/direct/forums/site/{}/forum/{}/topic/{topic_seg}.json",
                    encode_path_segment(site_id),
                    encode_path_segment(forum_id),
                ),
                _ => format!("/direct/forums/topic/{topic_seg}.json"),
            };
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "list_calendar_events" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: Option<String>,
                first_date: Option<String>,
                last_date: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = match clean_non_empty(&args.site_id) {
                Some(site_id) => {
                    format!(
                        "/direct/calendar/site/{}.json",
                        encode_path_segment(site_id)
                    )
                }
                None => "/direct/calendar/my.json".to_string(),
            };
            let mut query = Vec::new();
            if let Some(first_date) = clean_non_empty(&args.first_date) {
                query.push(("firstDate".into(), first_date.to_string()));
            }
            if let Some(last_date) = clean_non_empty(&args.last_date) {
                query.push(("lastDate".into(), last_date.to_string()));
            }
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &query,
                None,
                None,
                http,
            )?
        }
        "list_syllabus" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/syllabus/site/{}.json",
                non_empty_id(&args.site_id, "site_id")?
            );
            request_json(
                config,
                creds,
                cookie_header,
                "GET",
                &path,
                &[],
                None,
                None,
                http,
            )?
        }
        "save_assignment_draft" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: String,
                submission_id: Option<String>,
                submitted_text: Option<String>,
                #[serde(default)]
                attachments: Vec<String>,
            }
            let args: Args = parse_args(arguments)?;
            if args.assignment_id.trim().is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "argument 'assignment_id' must not be empty".into(),
                )));
            }
            let (method, path) = match clean_non_empty(&args.submission_id) {
                Some(sub_id) => (
                    "PUT",
                    format!(
                        "/direct/assignment/submission/{}",
                        encode_path_segment(sub_id)
                    ),
                ),
                None => ("POST", "/direct/assignment/submission".to_string()),
            };
            let mut payload = serde_json::Map::new();
            payload.insert(
                "assignmentId".into(),
                Value::String(args.assignment_id.trim().to_string()),
            );
            payload.insert("draft".into(), Value::Bool(true));
            payload.insert("status".into(), Value::String("draft".into()));
            if let Some(text) = args.submitted_text {
                payload.insert("submittedText".into(), Value::String(text));
            }
            if !args.attachments.is_empty() {
                payload.insert("attachments".into(), json!(args.attachments));
            }
            dispatch_json(
                config,
                creds,
                cookie_header,
                method,
                &path,
                &Value::Object(payload),
                http,
            )?
        }
        "submit_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: String,
                submission_id: Option<String>,
                submitted_text: Option<String>,
                #[serde(default)]
                attachments: Vec<String>,
                #[serde(default = "default_true")]
                accept_honor_pledge: bool,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            if args.assignment_id.trim().is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "argument 'assignment_id' must not be empty".into(),
                )));
            }
            let (method, path) = match clean_non_empty(&args.submission_id) {
                Some(sub_id) => (
                    "PUT",
                    format!(
                        "/direct/assignment/submission/{}",
                        encode_path_segment(sub_id)
                    ),
                ),
                None => ("POST", "/direct/assignment/submission".to_string()),
            };
            let mut payload = serde_json::Map::new();
            payload.insert(
                "assignmentId".into(),
                Value::String(args.assignment_id.trim().to_string()),
            );
            payload.insert("draft".into(), Value::Bool(false));
            payload.insert("status".into(), Value::String("submitted".into()));
            payload.insert("honorPledge".into(), Value::Bool(args.accept_honor_pledge));
            if let Some(text) = args.submitted_text {
                payload.insert("submittedText".into(), Value::String(text));
            }
            if !args.attachments.is_empty() {
                payload.insert("attachments".into(), json!(args.attachments));
            }
            dispatch_json(
                config,
                creds,
                cookie_header,
                method,
                &path,
                &Value::Object(payload),
                http,
            )?
        }
        "upload_resource" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
                filename: String,
                content_base64: String,
                #[serde(default = "default_root_path")]
                path: String,
                #[serde(default = "default_content_type")]
                content_type: String,
                description: Option<String>,
            }
            fn default_root_path() -> String {
                "/".into()
            }
            fn default_content_type() -> String {
                "application/octet-stream".into()
            }
            let args: Args = parse_args(arguments)?;
            let site_id = args.site_id.trim();
            let filename = args.filename.trim();
            if site_id.is_empty() || filename.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "arguments 'site_id' and 'filename' must not be empty".into(),
                )));
            }
            let file_bytes = decode_base64(&args.content_base64)?;
            let mut fields = vec![
                ("siteId", site_id),
                ("name", filename),
                ("path", args.path.as_str()),
                ("mimeType", args.content_type.as_str()),
            ];
            let desc = clean_non_empty(&args.description);
            if let Some(d) = desc {
                fields.push(("description", d));
            }
            let (ct_header, body) = build_multipart_form_data(
                &fields,
                Some(MultipartFile {
                    field_name: "file",
                    filename,
                    content_type: args.content_type.as_str(),
                    data: &file_bytes,
                }),
            );
            request_json(
                config,
                creds,
                cookie_header,
                "POST",
                "/direct/content/new",
                &[],
                Some(&ct_header),
                Some(&body),
                http,
            )?
        }
        "post_forum_message" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
                forum_id: String,
                topic_id: String,
                title: String,
                body: String,
                reply_to_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut payload = serde_json::Map::new();
            payload.insert("siteId".into(), Value::String(args.site_id));
            payload.insert("forumId".into(), Value::String(args.forum_id));
            payload.insert("topicId".into(), Value::String(args.topic_id));
            payload.insert("title".into(), Value::String(args.title));
            payload.insert("body".into(), Value::String(args.body));
            if let Some(reply_to) = clean_non_empty(&args.reply_to_id) {
                payload.insert("inReplyTo".into(), Value::String(reply_to.to_string()));
            }
            dispatch_json(
                config,
                creds,
                cookie_header,
                "POST",
                "/direct/forums/message",
                &Value::Object(payload),
                http,
            )?
        }
        "create_announcement" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
                title: String,
                body: String,
                #[serde(default = "default_site_access")]
                access: String,
            }
            fn default_site_access() -> String {
                "site".into()
            }
            let args: Args = parse_args(arguments)?;
            let payload = json!({
                "siteId": args.site_id,
                "title": args.title,
                "body": args.body,
                "announcementAccess": args.access,
            });
            dispatch_json(
                config,
                creds,
                cookie_header,
                "POST",
                "/direct/announcement/new",
                &payload,
                http,
            )?
        }
        "create_calendar_event" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
                title: String,
                start_time: String,
                #[serde(default = "default_duration")]
                duration_minutes: u64,
                description: Option<String>,
                location: Option<String>,
                #[serde(default = "default_event_type")]
                event_type: String,
            }
            fn default_duration() -> u64 {
                60
            }
            fn default_event_type() -> String {
                "Academic Calendar".into()
            }
            let args: Args = parse_args(arguments)?;
            let mut payload = serde_json::Map::new();
            payload.insert("siteId".into(), Value::String(args.site_id));
            payload.insert("title".into(), Value::String(args.title));
            payload.insert("firstTime".into(), Value::String(args.start_time));
            payload.insert("duration".into(), json!(args.duration_minutes));
            payload.insert("type".into(), Value::String(args.event_type));
            if let Some(desc) = clean_non_empty(&args.description) {
                payload.insert("description".into(), Value::String(desc.to_string()));
            }
            if let Some(loc) = clean_non_empty(&args.location) {
                payload.insert("location".into(), Value::String(loc.to_string()));
            }
            dispatch_json(
                config,
                creds,
                cookie_header,
                "POST",
                "/direct/calendar/new",
                &Value::Object(payload),
                http,
            )?
        }
        "create_site_note" => {
            #[derive(Deserialize)]
            struct Args {
                site_id: String,
                title: String,
                body: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/site/{}/note",
                non_empty_id(&args.site_id, "site_id")?
            );
            let payload = json!({
                "siteId": args.site_id.trim(),
                "title": args.title,
                "body": args.body,
            });
            dispatch_json(config, creds, cookie_header, "POST", &path, &payload, http)?
        }
        "mark_announcement_read" => {
            #[derive(Deserialize)]
            struct Args {
                announcement_id: String,
                site_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/direct/announcement/{}/read",
                non_empty_id(&args.announcement_id, "announcement_id")?
            );
            let mut payload = serde_json::Map::new();
            payload.insert("read".into(), Value::Bool(true));
            if let Some(site_id) = clean_non_empty(&args.site_id) {
                payload.insert("siteId".into(), Value::String(site_id.to_string()));
            }
            dispatch_json(
                config,
                creds,
                cookie_header,
                "POST",
                &path,
                &Value::Object(payload),
                http,
            )?
        }
        other => {
            return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
                "unknown tool: {other}"
            ))));
        }
    };
    Ok(text_result(value.to_string()))
}
