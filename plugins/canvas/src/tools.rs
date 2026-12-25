use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::canvas::{
    ApiClient, CanvasConfig, CanvasCredentials, CanvasError, CanvasMultiConfig, HttpClient,
    SiteSlot, UploadFileParams, percent_encode, refresh_oauth_token,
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
                "description": "Target Canvas site alias or slot from list_sites; defaults to default_site."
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
        // --- 18 read tools ---
        tool_def(
            "list_sites",
            "List configured Canvas sites",
            "Lists configured Canvas site slots, aliases, hosts, default marker, and auth mode without exposing secrets or URL paths.",
            empty_obj,
            read_annotations(false),
        ),
        tool_def(
            "get_user_profile",
            "Get user profile",
            "Fetches the profile of the authenticated user ('self') or specified Canvas user id.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "user_id": { "type": "string", "default": "self" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_courses",
            "List enrolled courses",
            "Lists Canvas courses accessible to the authenticated user.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "enrollment_state": { "type": "string", "enum": ["active", "invited_or_pending", "completed"] },
                    "include": { "type": "array", "items": { "type": "string" } },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_todo_items",
            "Get ToDo items",
            "Fetches the authenticated user's Canvas ToDo items.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_planner_items",
            "List planner items",
            "Lists Canvas planner items such as assignments, quizzes, discussions, and planner notes.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "start_date": { "type": "string" },
                    "end_date": { "type": "string" },
                    "context_codes": { "type": "array", "items": { "type": "string" } },
                    "filter": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_modules",
            "List course modules",
            "Lists modules inside a Canvas course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "include": { "type": "array", "items": { "type": "string" } },
                    "search_term": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_module_items",
            "List module items",
            "Lists items inside a Canvas course module.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "module_id": { "type": "integer", "minimum": 1 },
                    "include": { "type": "array", "items": { "type": "string" } },
                    "search_term": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id", "module_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_course_files",
            "List course files",
            "Lists files available in a Canvas course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "content_types": { "type": "array", "items": { "type": "string" } },
                    "search_term": { "type": "string" },
                    "sort": { "type": "string" },
                    "order": { "type": "string", "enum": ["asc", "desc"] },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_pages",
            "List course pages",
            "Lists wiki pages in a Canvas course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "sort": { "type": "string" },
                    "order": { "type": "string", "enum": ["asc", "desc"] },
                    "search_term": { "type": "string" },
                    "published": { "type": "boolean" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_page",
            "Get course page",
            "Fetches a specific Canvas course wiki page by its URL slug or page id.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "url_or_id": { "type": "string" }
                },
                "required": ["course_id", "url_or_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_assignments",
            "List assignments",
            "Lists assignments in a Canvas course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "include": { "type": "array", "items": { "type": "string" } },
                    "search_term": { "type": "string" },
                    "bucket": { "type": "string" },
                    "order_by": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_assignment_submission",
            "Get assignment submission",
            "Fetches submission status, score, and optional comments/rubric for an assignment.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "assignment_id": { "type": "integer", "minimum": 1 },
                    "user_id": { "type": "string", "default": "self" },
                    "include": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["course_id", "assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_grades",
            "Get course grades",
            "Fetches enrollment grade summaries and optionally per-assignment submissions for a course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "user_id": { "type": "string", "default": "self" },
                    "include_submissions": { "type": "boolean", "default": true }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_quizzes",
            "List quizzes",
            "Lists classic quizzes in a Canvas course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "search_term": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_quiz_submissions",
            "List quiz submissions",
            "Lists submissions for a Canvas classic quiz.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "quiz_id": { "type": "integer", "minimum": 1 },
                    "include": { "type": "array", "items": { "type": "string" } },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id", "quiz_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_announcements",
            "List announcements",
            "Lists announcements across one or more Canvas context codes or course ids.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "context_codes": { "type": "array", "items": { "type": "string" } },
                    "course_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } },
                    "start_date": { "type": "string" },
                    "end_date": { "type": "string" },
                    "active_only": { "type": "boolean" },
                    "latest_only": { "type": "boolean" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_discussions",
            "List discussions",
            "Lists discussion topics in a Canvas course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "only_announcements": { "type": "boolean" },
                    "search_term": { "type": "string" },
                    "order_by": { "type": "string" },
                    "scope": { "type": "string" },
                    "per_page": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_discussion_view",
            "Get discussion view",
            "Fetches the full threaded view and entries of a Canvas discussion topic.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "topic_id": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id", "topic_id"]
            })),
            read_annotations(true),
        ),
        // --- 10 write tools (default_policy: ask) ---
        tool_def(
            "submit_assignment",
            "Submit assignment",
            "Submits a Canvas assignment using online_text_entry, online_url, or online_upload (with file_ids) and an optional comment.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "assignment_id": { "type": "integer", "minimum": 1 },
                    "submission_type": { "type": "string", "enum": ["online_text_entry", "online_url", "online_upload"] },
                    "body": { "type": "string" },
                    "url": { "type": "string" },
                    "file_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } },
                    "comment": { "type": "string" }
                },
                "required": ["course_id", "assignment_id", "submission_type"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "upload_submission_file",
            "Upload submission file",
            "Uploads a base64-encoded file for an assignment submission using Canvas's 3-step upload flow.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "assignment_id": { "type": "integer", "minimum": 1 },
                    "filename": { "type": "string" },
                    "filecontent_base64": { "type": "string" },
                    "content_type": { "type": "string", "default": "application/octet-stream" }
                },
                "required": ["course_id", "assignment_id", "filename", "filecontent_base64"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "add_submission_comment",
            "Add submission comment",
            "Adds a comment to an assignment submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "assignment_id": { "type": "integer", "minimum": 1 },
                    "comment": { "type": "string" },
                    "user_id": { "type": "string", "default": "self" }
                },
                "required": ["course_id", "assignment_id", "comment"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "start_quiz_submission",
            "Start quiz submission",
            "Starts or resumes a Canvas classic quiz submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "quiz_id": { "type": "integer", "minimum": 1 },
                    "access_code": { "type": "string" },
                    "preview": { "type": "boolean" }
                },
                "required": ["course_id", "quiz_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "answer_quiz_questions",
            "Answer quiz questions",
            "Submits answers for questions in an active Canvas quiz submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "quiz_submission_id": { "type": "integer", "minimum": 1 },
                    "attempt": { "type": "integer", "minimum": 1 },
                    "validation_token": { "type": "string" },
                    "quiz_questions": { "type": "array", "items": { "type": "object" }, "minItems": 1 },
                    "access_code": { "type": "string" }
                },
                "required": ["quiz_submission_id", "attempt", "validation_token", "quiz_questions"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "complete_quiz_submission",
            "Complete quiz submission",
            "Finalizes and submits a Canvas classic quiz submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "quiz_id": { "type": "integer", "minimum": 1 },
                    "submission_id": { "type": "integer", "minimum": 1 },
                    "attempt": { "type": "integer", "minimum": 1 },
                    "validation_token": { "type": "string" },
                    "access_code": { "type": "string" }
                },
                "required": ["course_id", "quiz_id", "submission_id", "attempt", "validation_token"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "post_discussion_entry",
            "Post discussion entry",
            "Creates a top-level entry in a Canvas course discussion topic.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "topic_id": { "type": "integer", "minimum": 1 },
                    "message": { "type": "string" }
                },
                "required": ["course_id", "topic_id", "message"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "reply_discussion_entry",
            "Reply to discussion entry",
            "Posts a reply to an existing entry in a Canvas course discussion topic.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "topic_id": { "type": "integer", "minimum": 1 },
                    "entry_id": { "type": "integer", "minimum": 1 },
                    "message": { "type": "string" }
                },
                "required": ["course_id", "topic_id", "entry_id", "message"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_planner_note",
            "Create planner note",
            "Creates a personal Canvas planner note.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "details": { "type": "string" },
                    "todo_date": { "type": "string" },
                    "course_id": { "type": "integer", "minimum": 1 },
                    "linked_object_type": { "type": "string" },
                    "linked_object_id": { "type": "integer", "minimum": 1 }
                },
                "required": ["title"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "send_conversation",
            "Send conversation message",
            "Sends a Canvas inbox conversation message to one or more recipients.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "recipients": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    "subject": { "type": "string" },
                    "body": { "type": "string" },
                    "group_conversation": { "type": "boolean" },
                    "context_code": { "type": "string" },
                    "force_new": { "type": "boolean" }
                },
                "required": ["recipients", "body"]
            })),
            write_annotations(true),
        ),
    ]
}

pub fn map_canvas_error(err: CanvasError) -> ToolError {
    match err {
        CanvasError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        CanvasError::InvalidConfig(msg) | CanvasError::InvalidInput(msg) => {
            ToolError::InvalidInput(msg.to_string())
        }
        CanvasError::InvalidSite(msg) => ToolError::InvalidInput(msg),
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

/// Returns sanitized site metadata without tokens, client secrets, or URL paths.
pub fn list_sites_result(
    config: &CanvasMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> CanvasCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config.configured_sites().map_err(map_canvas_error)?;
    let default_slot = config.resolve_site(None).map_err(map_canvas_error)?.slot;
    let default_id = config.default_site_identifier().map_err(map_canvas_error)?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(map_canvas_error)?;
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
    config: &CanvasMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> CanvasCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(map_canvas_error)?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn push_opt_str(query: &mut Vec<(String, String)>, key: &str, value: Option<String>) {
    if let Some(v) = value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        query.push((key.to_string(), v));
    }
}

fn push_opt_u64(query: &mut Vec<(String, String)>, key: &str, value: Option<u64>) {
    if let Some(v) = value {
        query.push((key.to_string(), v.to_string()));
    }
}

fn push_opt_bool(query: &mut Vec<(String, String)>, key: &str, value: Option<bool>) {
    if let Some(v) = value {
        query.push((
            key.to_string(),
            if v { "true" } else { "false" }.to_string(),
        ));
    }
}

fn push_array_param(query: &mut Vec<(String, String)>, key: &str, values: Vec<String>) {
    let param_key = format!("{key}[]");
    for v in values {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            query.push((param_key.clone(), trimmed.to_string()));
        }
    }
}

fn validate_user_id(raw: &str) -> Result<&str, ToolError> {
    let trimmed = raw.trim();
    if trimmed == "self" || (!trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit())) {
        Ok(trimmed)
    } else {
        Err(ToolError::InvalidInput(
            "user_id must be 'self' or a numeric Canvas user id".into(),
        ))
    }
}

fn default_self() -> String {
    "self".to_string()
}

fn default_true() -> bool {
    true
}

fn default_octet_stream() -> String {
    "application/octet-stream".to_string()
}

fn is_read_only_tool(name: &str) -> bool {
    list_tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.annotations.read_only)
}

enum DispatchError {
    Tool(ToolError),
    Canvas(CanvasError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<CanvasError> for DispatchError {
    fn from(err: CanvasError) -> Self {
        Self::Canvas(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::Canvas(err) => map_canvas_error(err),
        }
    }
}

pub fn dispatch_tool(
    name: &str,
    arguments: &str,
    config: &CanvasConfig,
    token: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    dispatch_tool_raw(name, arguments, config, token, &[], http)
        .map_err(DispatchError::into_tool_error)
}

/// Dispatches a tool using the site's static access token when configured,
/// refreshing once via `POST {base_url}/login/oauth2/token` when Canvas returns
/// HTTP 401 and OAuth2 refresh credentials are configured for the slot.
pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &CanvasConfig,
    creds: &CanvasCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    let token_creds = TokenCredentials::new(creds.token.clone(), creds.has_refresh_credentials());
    let redact_list = creds.secret_values();
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |tok| dispatch_tool_raw(name, arguments, config, tok, &redact_list, http),
        |err| match err {
            DispatchError::Canvas(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || refresh_oauth_token(config, creds, http).map_err(DispatchError::Canvas),
    )
    .map_err(DispatchError::into_tool_error)
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &CanvasConfig,
    token: &str,
    redact_list: &[&str],
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let client = ApiClient {
        config,
        token,
        redact_list,
        http,
    };
    let value = match name {
        "get_user_profile" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default = "default_self")]
                user_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let uid = validate_user_id(&args.user_id)?;
            client.request("GET", &format!("/api/v1/users/{uid}/profile"), &[], None)?
        }
        "list_courses" => {
            #[derive(Deserialize)]
            struct Args {
                enrollment_state: Option<String>,
                #[serde(default)]
                include: Vec<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_str(&mut query, "enrollment_state", args.enrollment_state);
            push_array_param(&mut query, "include", args.include);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request("GET", "/api/v1/courses", &query, None)?
        }
        "get_todo_items" => {
            #[derive(Deserialize)]
            struct Args {
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request("GET", "/api/v1/users/self/todo", &query, None)?
        }
        "list_planner_items" => {
            #[derive(Deserialize)]
            struct Args {
                start_date: Option<String>,
                end_date: Option<String>,
                #[serde(default)]
                context_codes: Vec<String>,
                filter: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_str(&mut query, "start_date", args.start_date);
            push_opt_str(&mut query, "end_date", args.end_date);
            push_array_param(&mut query, "context_codes", args.context_codes);
            push_opt_str(&mut query, "filter", args.filter);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request("GET", "/api/v1/planner/items", &query, None)?
        }
        "list_modules" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                #[serde(default)]
                include: Vec<String>,
                search_term: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_array_param(&mut query, "include", args.include);
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/modules", args.course_id),
                &query,
                None,
            )?
        }
        "list_module_items" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                module_id: u64,
                #[serde(default)]
                include: Vec<String>,
                search_term: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_array_param(&mut query, "include", args.include);
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!(
                    "/api/v1/courses/{}/modules/{}/items",
                    args.course_id, args.module_id
                ),
                &query,
                None,
            )?
        }
        "list_course_files" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                #[serde(default)]
                content_types: Vec<String>,
                search_term: Option<String>,
                sort: Option<String>,
                order: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_array_param(&mut query, "content_types", args.content_types);
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_str(&mut query, "sort", args.sort);
            push_opt_str(&mut query, "order", args.order);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/files", args.course_id),
                &query,
                None,
            )?
        }
        "list_pages" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                sort: Option<String>,
                order: Option<String>,
                search_term: Option<String>,
                published: Option<bool>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_str(&mut query, "sort", args.sort);
            push_opt_str(&mut query, "order", args.order);
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_bool(&mut query, "published", args.published);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/pages", args.course_id),
                &query,
                None,
            )?
        }
        "get_page" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                url_or_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let slug = args.url_or_id.trim();
            if slug.is_empty() || slug == "." || slug == ".." {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "url_or_id must be non-empty and not '.' or '..'".into(),
                )));
            }
            let encoded = percent_encode(slug);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/pages/{encoded}", args.course_id),
                &[],
                None,
            )?
        }
        "list_assignments" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                #[serde(default)]
                include: Vec<String>,
                search_term: Option<String>,
                bucket: Option<String>,
                order_by: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_array_param(&mut query, "include", args.include);
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_str(&mut query, "bucket", args.bucket);
            push_opt_str(&mut query, "order_by", args.order_by);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/assignments", args.course_id),
                &query,
                None,
            )?
        }
        "get_assignment_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                assignment_id: u64,
                #[serde(default = "default_self")]
                user_id: String,
                #[serde(default)]
                include: Vec<String>,
            }
            let args: Args = parse_args(arguments)?;
            let uid = validate_user_id(&args.user_id)?;
            let mut query = Vec::new();
            push_array_param(&mut query, "include", args.include);
            client.request(
                "GET",
                &format!(
                    "/api/v1/courses/{}/assignments/{}/submissions/{uid}",
                    args.course_id, args.assignment_id
                ),
                &query,
                None,
            )?
        }
        "get_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                #[serde(default = "default_self")]
                user_id: String,
                #[serde(default = "default_true")]
                include_submissions: bool,
            }
            let args: Args = parse_args(arguments)?;
            let uid = validate_user_id(&args.user_id)?;
            let enrollments = client.request(
                "GET",
                &format!("/api/v1/courses/{}/enrollments", args.course_id),
                &[
                    ("user_id".into(), uid.into()),
                    ("include[]".into(), "current_points".into()),
                ],
                None,
            )?;
            if args.include_submissions {
                let submissions = client.request(
                    "GET",
                    &format!("/api/v1/courses/{}/students/submissions", args.course_id),
                    &[
                        ("student_ids[]".into(), uid.into()),
                        ("include[]".into(), "assignment".into()),
                    ],
                    None,
                )?;
                json!({
                    "enrollments": enrollments,
                    "submissions": submissions,
                })
            } else {
                json!({ "enrollments": enrollments })
            }
        }
        "list_quizzes" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                search_term: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/quizzes", args.course_id),
                &query,
                None,
            )?
        }
        "list_quiz_submissions" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                quiz_id: u64,
                #[serde(default)]
                include: Vec<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_array_param(&mut query, "include", args.include);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!(
                    "/api/v1/courses/{}/quizzes/{}/submissions",
                    args.course_id, args.quiz_id
                ),
                &query,
                None,
            )?
        }
        "list_announcements" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default)]
                context_codes: Vec<String>,
                #[serde(default)]
                course_ids: Vec<u64>,
                start_date: Option<String>,
                end_date: Option<String>,
                active_only: Option<bool>,
                latest_only: Option<bool>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut codes = args.context_codes;
            for cid in args.course_ids {
                codes.push(format!("course_{cid}"));
            }
            let mut query = Vec::new();
            push_array_param(&mut query, "context_codes", codes);
            if query.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "provide at least one context_code or course_id".into(),
                )));
            }
            push_opt_str(&mut query, "start_date", args.start_date);
            push_opt_str(&mut query, "end_date", args.end_date);
            push_opt_bool(&mut query, "active_only", args.active_only);
            push_opt_bool(&mut query, "latest_only", args.latest_only);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request("GET", "/api/v1/announcements", &query, None)?
        }
        "list_discussions" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                only_announcements: Option<bool>,
                search_term: Option<String>,
                order_by: Option<String>,
                scope: Option<String>,
                per_page: Option<u64>,
                page: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_bool(&mut query, "only_announcements", args.only_announcements);
            push_opt_str(&mut query, "search_term", args.search_term);
            push_opt_str(&mut query, "order_by", args.order_by);
            push_opt_str(&mut query, "scope", args.scope);
            push_opt_u64(&mut query, "per_page", args.per_page);
            push_opt_u64(&mut query, "page", args.page);
            client.request(
                "GET",
                &format!("/api/v1/courses/{}/discussion_topics", args.course_id),
                &query,
                None,
            )?
        }
        "get_discussion_view" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                topic_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            client.request(
                "GET",
                &format!(
                    "/api/v1/courses/{}/discussion_topics/{}/view",
                    args.course_id, args.topic_id
                ),
                &[],
                None,
            )?
        }
        "submit_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                assignment_id: u64,
                submission_type: String,
                body: Option<String>,
                url: Option<String>,
                file_ids: Option<Vec<u64>>,
                comment: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut submission = serde_json::Map::new();
            submission.insert("submission_type".into(), json!(args.submission_type));
            match args.submission_type.as_str() {
                "online_text_entry" => {
                    let body = args.body.ok_or_else(|| {
                        DispatchError::Tool(ToolError::InvalidInput(
                            "body is required for online_text_entry".into(),
                        ))
                    })?;
                    submission.insert("body".into(), json!(body));
                }
                "online_url" => {
                    let url = args
                        .url
                        .map(|s| s.trim().to_string())
                        .filter(|s| {
                            (s.starts_with("https://") || s.starts_with("http://"))
                                && !s.chars().any(char::is_whitespace)
                        })
                        .ok_or_else(|| {
                            DispatchError::Tool(ToolError::InvalidInput(
                                "valid http(s) url is required for online_url".into(),
                            ))
                        })?;
                    submission.insert("url".into(), json!(url));
                }
                "online_upload" => {
                    let ids = args.file_ids.filter(|v| !v.is_empty()).ok_or_else(|| {
                        DispatchError::Tool(ToolError::InvalidInput(
                            "non-empty file_ids is required for online_upload".into(),
                        ))
                    })?;
                    submission.insert("file_ids".into(), json!(ids));
                }
                _ => {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "submission_type must be online_text_entry, online_url, or online_upload"
                            .into(),
                    )));
                }
            }
            let mut payload = serde_json::Map::new();
            payload.insert("submission".into(), Value::Object(submission));
            if let Some(comment) = args
                .comment
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                payload.insert("comment".into(), json!({ "text_comment": comment }));
            }
            client.request(
                "POST",
                &format!(
                    "/api/v1/courses/{}/assignments/{}/submissions",
                    args.course_id, args.assignment_id
                ),
                &[],
                Some(&Value::Object(payload)),
            )?
        }
        "upload_submission_file" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                assignment_id: u64,
                filename: String,
                filecontent_base64: String,
                #[serde(default = "default_octet_stream")]
                content_type: String,
            }
            let args: Args = parse_args(arguments)?;
            client.upload_submission_file(UploadFileParams {
                course_id: args.course_id,
                assignment_id: args.assignment_id,
                filename: &args.filename,
                content_type: &args.content_type,
                filecontent_base64: &args.filecontent_base64,
            })?
        }
        "add_submission_comment" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                assignment_id: u64,
                comment: String,
                #[serde(default = "default_self")]
                user_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let uid = validate_user_id(&args.user_id)?;
            let comment = args.comment.trim();
            if comment.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "comment must be non-empty".into(),
                )));
            }
            let body = json!({ "comment": { "text_comment": comment } });
            client.request(
                "PUT",
                &format!(
                    "/api/v1/courses/{}/assignments/{}/submissions/{uid}",
                    args.course_id, args.assignment_id
                ),
                &[],
                Some(&body),
            )?
        }
        "start_quiz_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                quiz_id: u64,
                access_code: Option<String>,
                preview: Option<bool>,
            }
            let args: Args = parse_args(arguments)?;
            let mut body = serde_json::Map::new();
            if let Some(code) = args
                .access_code
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("access_code".into(), json!(code));
            }
            if let Some(preview) = args.preview {
                body.insert("preview".into(), json!(preview));
            }
            client.request(
                "POST",
                &format!(
                    "/api/v1/courses/{}/quizzes/{}/submissions",
                    args.course_id, args.quiz_id
                ),
                &[],
                Some(&Value::Object(body)),
            )?
        }
        "answer_quiz_questions" => {
            #[derive(Deserialize)]
            struct Args {
                quiz_submission_id: u64,
                attempt: u64,
                validation_token: String,
                quiz_questions: Vec<Value>,
                access_code: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            if args.attempt == 0 {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "attempt must be >= 1".into(),
                )));
            }
            let validation_token = args.validation_token.trim();
            if validation_token.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "validation_token must be non-empty".into(),
                )));
            }
            if args.quiz_questions.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "quiz_questions must be non-empty".into(),
                )));
            }
            let mut body = serde_json::Map::new();
            body.insert("attempt".into(), json!(args.attempt));
            body.insert("validation_token".into(), json!(validation_token));
            body.insert("quiz_questions".into(), json!(args.quiz_questions));
            if let Some(code) = args
                .access_code
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("access_code".into(), json!(code));
            }
            client.request(
                "POST",
                &format!(
                    "/api/v1/quiz_submissions/{}/questions",
                    args.quiz_submission_id
                ),
                &[],
                Some(&Value::Object(body)),
            )?
        }
        "complete_quiz_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                quiz_id: u64,
                submission_id: u64,
                attempt: u64,
                validation_token: String,
                access_code: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            if args.attempt == 0 {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "attempt must be >= 1".into(),
                )));
            }
            let validation_token = args.validation_token.trim();
            if validation_token.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "validation_token must be non-empty".into(),
                )));
            }
            let mut body = serde_json::Map::new();
            body.insert("attempt".into(), json!(args.attempt));
            body.insert("validation_token".into(), json!(validation_token));
            if let Some(code) = args
                .access_code
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("access_code".into(), json!(code));
            }
            client.request(
                "POST",
                &format!(
                    "/api/v1/courses/{}/quizzes/{}/submissions/{}/complete",
                    args.course_id, args.quiz_id, args.submission_id
                ),
                &[],
                Some(&Value::Object(body)),
            )?
        }
        "post_discussion_entry" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                topic_id: u64,
                message: String,
            }
            let args: Args = parse_args(arguments)?;
            let message = args.message.trim();
            if message.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "message must be non-empty".into(),
                )));
            }
            client.request(
                "POST",
                &format!(
                    "/api/v1/courses/{}/discussion_topics/{}/entries",
                    args.course_id, args.topic_id
                ),
                &[],
                Some(&json!({ "message": message })),
            )?
        }
        "reply_discussion_entry" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                topic_id: u64,
                entry_id: u64,
                message: String,
            }
            let args: Args = parse_args(arguments)?;
            let message = args.message.trim();
            if message.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "message must be non-empty".into(),
                )));
            }
            client.request(
                "POST",
                &format!(
                    "/api/v1/courses/{}/discussion_topics/{}/entries/{}/replies",
                    args.course_id, args.topic_id, args.entry_id
                ),
                &[],
                Some(&json!({ "message": message })),
            )?
        }
        "create_planner_note" => {
            #[derive(Deserialize)]
            struct Args {
                title: String,
                details: Option<String>,
                todo_date: Option<String>,
                course_id: Option<u64>,
                linked_object_type: Option<String>,
                linked_object_id: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let title = args.title.trim();
            if title.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "title must be non-empty".into(),
                )));
            }
            let mut body = serde_json::Map::new();
            body.insert("title".into(), json!(title));
            if let Some(details) = args.details.filter(|s| !s.trim().is_empty()) {
                body.insert("details".into(), json!(details));
            }
            if let Some(todo_date) = args
                .todo_date
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("todo_date".into(), json!(todo_date));
            }
            if let Some(course_id) = args.course_id {
                body.insert("course_id".into(), json!(course_id));
            }
            if let Some(lot) = args
                .linked_object_type
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("linked_object_type".into(), json!(lot));
            }
            if let Some(loid) = args.linked_object_id {
                body.insert("linked_object_id".into(), json!(loid));
            }
            client.request(
                "POST",
                "/api/v1/planner_notes",
                &[],
                Some(&Value::Object(body)),
            )?
        }
        "send_conversation" => {
            #[derive(Deserialize)]
            struct Args {
                recipients: Vec<String>,
                subject: Option<String>,
                body: String,
                group_conversation: Option<bool>,
                context_code: Option<String>,
                force_new: Option<bool>,
            }
            let args: Args = parse_args(arguments)?;
            let recipients: Vec<String> = args
                .recipients
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if recipients.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "recipients must be non-empty".into(),
                )));
            }
            let body_text = args.body.trim();
            if body_text.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "body must be non-empty".into(),
                )));
            }
            let mut body = serde_json::Map::new();
            body.insert("recipients".into(), json!(recipients));
            body.insert("body".into(), json!(body_text));
            if let Some(subject) = args
                .subject
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("subject".into(), json!(subject));
            }
            if let Some(group) = args.group_conversation {
                body.insert("group_conversation".into(), json!(group));
            }
            if let Some(ctx) = args
                .context_code
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                body.insert("context_code".into(), json!(ctx));
            }
            if let Some(force_new) = args.force_new {
                body.insert("force_new".into(), json!(force_new));
            }
            client.request(
                "POST",
                "/api/v1/conversations",
                &[],
                Some(&Value::Object(body)),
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
