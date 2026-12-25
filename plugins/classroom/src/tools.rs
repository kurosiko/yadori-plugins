use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::classroom::{
    ApiRequest, ClassroomCredentials, ClassroomError, ClassroomMultiConfig, ClassroomSiteConfig,
    HttpClient, SiteSlot, call_api, percent_encode, refresh_access_token,
};

const MAX_GRADE_PAGES: usize = 10;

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
                "description": "Target Google Classroom account alias or slot from list_sites; defaults to default_site."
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
        // --- 16 read tools ---
        tool_def(
            "list_sites",
            "登録済みアカウントの一覧",
            "Lists configured Google Classroom account slots, aliases, hosts, account_email, default marker, and auth_mode without exposing secrets or URL paths.",
            empty_obj,
            read_annotations(false),
        ),
        tool_def(
            "get_user_profile",
            "ユーザープロフィールの確認",
            "Fetches a Google Classroom user profile (defaults to 'me').",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "user_id": { "type": "string", "description": "User ID, email, or 'me' (default)." }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_courses",
            "コース一覧",
            "Lists Google Classroom courses accessible to the authenticated user.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "student_id": { "type": "string" },
                    "teacher_id": { "type": "string" },
                    "course_states": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["ACTIVE", "ARCHIVED", "PROVISIONED", "DECLINED", "SUSPENDED"] }
                    },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_course",
            "コース詳細の確認",
            "Fetches metadata for a single Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_topics",
            "トピック一覧",
            "Lists topics inside a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_announcements",
            "お知らせ一覧",
            "Lists announcements in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "announcement_states": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["PUBLISHED", "DRAFT", "DELETED"] }
                    },
                    "order_by": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_course_materials",
            "教材一覧",
            "Lists course work materials in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "material_states": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["PUBLISHED", "DRAFT", "DELETED"] }
                    },
                    "order_by": { "type": "string" },
                    "material_drive_id": { "type": "string" },
                    "material_link": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_course_material",
            "教材詳細の確認",
            "Fetches a single course work material item.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "material_id": { "type": "string" }
                },
                "required": ["course_id", "material_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_coursework",
            "課題一覧",
            "Lists assignments and questions (courseWork) in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_states": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["PUBLISHED", "DRAFT", "DELETED"] }
                    },
                    "order_by": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_coursework",
            "課題詳細の確認",
            "Fetches a single courseWork item.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" }
                },
                "required": ["course_id", "coursework_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_submissions",
            "提出物一覧",
            "Lists student submissions for a courseWork item. Pass coursework_id '-' (or omit it) to list submissions across all coursework in the course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string", "default": "-" },
                    "user_id": { "type": "string" },
                    "states": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["NEW", "CREATED", "TURNED_IN", "RETURNED", "RECLAIMED_BY_STUDENT"] }
                    },
                    "late": { "type": "string", "enum": ["LATE_VALUES_UNSPECIFIED", "LATE_ONLY", "NOT_LATE_ONLY"] },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_submission",
            "提出物詳細の確認",
            "Fetches a single student submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["course_id", "coursework_id", "submission_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_grades",
            "成績一覧",
            "Aggregates courseWork maxPoints with courseWork/-/studentSubmissions grades for a course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "user_id": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_teachers",
            "教師一覧",
            "Lists teachers in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_students",
            "生徒一覧",
            "Lists students in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_invitations",
            "招待一覧",
            "Lists Google Classroom course invitations.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "user_id": { "type": "string" },
                    "course_id": { "type": "string" },
                    "page_size": { "type": "integer", "minimum": 1 },
                    "page_token": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        // --- 10 write tools (default_policy: ask) ---
        tool_def(
            "turn_in_submission",
            "提出物を提出",
            "Turns in a student submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["course_id", "coursework_id", "submission_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "reclaim_submission",
            "提出物を取り下げ",
            "Reclaims a previously turned-in student submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["course_id", "coursework_id", "submission_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "modify_submission_attachments",
            "提出物の添付ファイルを編集",
            "Adds attachments (link, driveFile, youTubeVideo, or form) to an assignment submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" },
                    "submission_id": { "type": "string" },
                    "add_attachments": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "description": "Specify exactly one of link, driveFile, youTubeVideo, or form.",
                            "properties": {
                                "link": {
                                    "type": "object",
                                    "properties": {
                                        "url": { "type": "string" },
                                        "title": { "type": "string" }
                                    },
                                    "required": ["url"]
                                },
                                "driveFile": {
                                    "type": "object",
                                    "properties": {
                                        "id": { "type": "string" },
                                        "title": { "type": "string" }
                                    },
                                    "required": ["id"]
                                },
                                "youTubeVideo": {
                                    "type": "object",
                                    "properties": {
                                        "id": { "type": "string" },
                                        "title": { "type": "string" }
                                    },
                                    "required": ["id"]
                                },
                                "form": {
                                    "type": "object",
                                    "properties": {
                                        "formUrl": { "type": "string" },
                                        "title": { "type": "string" }
                                    },
                                    "required": ["formUrl"]
                                }
                            }
                        }
                    }
                },
                "required": ["course_id", "coursework_id", "submission_id", "add_attachments"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "patch_submission_grade",
            "提出物の採点を更新",
            "Updates assignedGrade and/or draftGrade on a student submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" },
                    "submission_id": { "type": "string" },
                    "assigned_grade": { "type": "number" },
                    "draft_grade": { "type": "number" }
                },
                "required": ["course_id", "coursework_id", "submission_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "return_submission",
            "提出物を返却",
            "Returns a graded student submission to the student.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "coursework_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["course_id", "coursework_id", "submission_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "create_announcement",
            "お知らせを作成",
            "Creates an announcement in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "text": { "type": "string" },
                    "state": { "type": "string", "enum": ["PUBLISHED", "DRAFT"] },
                    "materials": { "type": "array", "items": { "type": "object" } },
                    "scheduled_time": { "type": "string" },
                    "assignee_mode": { "type": "string" },
                    "individual_students_options": { "type": "object" }
                },
                "required": ["course_id", "text"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_coursework",
            "課題を作成",
            "Creates an assignment or question (courseWork) in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "work_type": { "type": "string", "enum": ["ASSIGNMENT", "SHORT_ANSWER_QUESTION", "MULTIPLE_CHOICE_QUESTION"], "default": "ASSIGNMENT" },
                    "state": { "type": "string", "enum": ["PUBLISHED", "DRAFT"] },
                    "max_points": { "type": "number", "minimum": 0 },
                    "topic_id": { "type": "string" },
                    "due_date": { "type": "object" },
                    "due_time": { "type": "object" },
                    "materials": { "type": "array", "items": { "type": "object" } },
                    "scheduled_time": { "type": "string" },
                    "submission_modification_mode": { "type": "string" },
                    "assignee_mode": { "type": "string" },
                    "multiple_choice_question": { "type": "object" }
                },
                "required": ["course_id", "title"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_course_material",
            "教材を作成",
            "Creates a courseWorkMaterial item in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "state": { "type": "string", "enum": ["PUBLISHED", "DRAFT"] },
                    "topic_id": { "type": "string" },
                    "materials": { "type": "array", "items": { "type": "object" } },
                    "scheduled_time": { "type": "string" },
                    "assignee_mode": { "type": "string" }
                },
                "required": ["course_id", "title"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_topic",
            "トピックを作成",
            "Creates a topic in a Google Classroom course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "name": { "type": "string" }
                },
                "required": ["course_id", "name"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "accept_invitation",
            "招待を承諾",
            "Accepts a Google Classroom invitation.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "invitation_id": { "type": "string" }
                },
                "required": ["invitation_id"]
            })),
            write_annotations(true),
        ),
    ]
}

pub fn map_classroom_error(err: ClassroomError) -> ToolError {
    match err {
        ClassroomError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        ClassroomError::InvalidConfig(msg) => ToolError::InvalidInput(msg.to_string()),
        ClassroomError::InvalidSite(msg) => ToolError::InvalidInput(msg),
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

/// Returns sanitized account metadata without secrets or URL paths.
pub fn list_sites_result(
    config: &ClassroomMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> ClassroomCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config.configured_sites().map_err(map_classroom_error)?;
    let default_slot = config.resolve_site(None).map_err(map_classroom_error)?.slot;
    let default_id = config
        .default_site_identifier()
        .map_err(map_classroom_error)?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(map_classroom_error)?;
        let creds = creds_for_slot(site.slot);
        entries.push(json!({
            "slot": site.slot.slot_name(),
            "alias": site.alias,
            "host": host,
            "account_email": site.account_email,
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
    config: &ClassroomMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> ClassroomCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(map_classroom_error)?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

enum DispatchError {
    Tool(ToolError),
    Classroom(ClassroomError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<ClassroomError> for DispatchError {
    fn from(err: ClassroomError) -> Self {
        Self::Classroom(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::Classroom(err) => map_classroom_error(err),
        }
    }
}

fn is_read_only_tool(name: &str) -> bool {
    list_tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.annotations.read_only)
}

/// Dispatches a tool using the account's `access_token` when configured,
/// refreshing once via OAuth2 `refresh_token` on HTTP 401 (pre-dispatch auth
/// rejection). Starts directly with refresh when `access_token` is omitted.
pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &ClassroomSiteConfig,
    creds: &ClassroomCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    let token_creds =
        TokenCredentials::new(creds.access_token.clone(), creds.has_refresh_credentials());
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |tok| dispatch_tool_raw(name, arguments, config, tok, creds, http),
        |err| match err {
            DispatchError::Classroom(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || refresh_access_token(config, creds, http).map_err(DispatchError::Classroom),
    )
    .map_err(DispatchError::into_tool_error)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn require_non_empty<'a>(value: &'a str, field: &str) -> Result<&'a str, ToolError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ToolError::InvalidInput(format!(
            "argument '{field}' must not be empty"
        )));
    }
    Ok(trimmed)
}

fn require_segment(value: &str, field: &str) -> Result<String, ToolError> {
    let trimmed = require_non_empty(value, field)?;
    if trimmed == "." || trimmed == ".." {
        return Err(ToolError::InvalidInput(format!(
            "argument '{field}' must not be '.' or '..'"
        )));
    }
    Ok(percent_encode(trimmed))
}

fn push_opt(params: &mut Vec<(String, String)>, key: &str, value: &Option<String>) {
    if let Some(v) = value.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        params.push((key.to_string(), v.to_string()));
    }
}

fn push_page_size(
    params: &mut Vec<(String, String)>,
    page_size: Option<u32>,
) -> Result<(), ToolError> {
    if let Some(n) = page_size {
        if n == 0 {
            return Err(ToolError::InvalidInput(
                "argument 'page_size' must be >= 1".into(),
            ));
        }
        params.push(("pageSize".to_string(), n.to_string()));
    }
    Ok(())
}

fn push_multi(params: &mut Vec<(String, String)>, key: &str, values: &[String]) {
    for v in values {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            params.push((key.to_string(), trimmed.to_string()));
        }
    }
}

fn insert_opt_str(map: &mut Map<String, Value>, key: &str, value: Option<String>) {
    if let Some(v) = value.filter(|s| !s.trim().is_empty()) {
        map.insert(key.to_string(), Value::String(v));
    }
}

fn insert_opt_value(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(v) = value {
        map.insert(key.to_string(), v);
    }
}

fn validate_attachments(raw: Vec<Value>) -> Result<Vec<Value>, ToolError> {
    if raw.is_empty() {
        return Err(ToolError::InvalidInput(
            "argument 'add_attachments' must contain at least one attachment".into(),
        ));
    }
    let mut normalized = Vec::with_capacity(raw.len());
    for item in raw {
        let obj = item.as_object().ok_or_else(|| {
            ToolError::InvalidInput("each attachment must be a JSON object".into())
        })?;
        let present: Vec<&str> = ["link", "driveFile", "youTubeVideo", "form"]
            .into_iter()
            .filter(|k| obj.contains_key(*k))
            .collect();
        if present.len() != 1 || obj.len() != 1 {
            return Err(ToolError::InvalidInput(
                "each attachment must specify exactly one of: link, driveFile, youTubeVideo, form"
                    .into(),
            ));
        }
        let kind = present[0];
        let inner = obj[kind].as_object().ok_or_else(|| {
            ToolError::InvalidInput(format!("attachment.{kind} must be a JSON object"))
        })?;
        let mut clean_inner = Map::new();
        let req_key = match kind {
            "link" => "url",
            "driveFile" | "youTubeVideo" => "id",
            "form" => "formUrl",
            _ => unreachable!(),
        };
        let req_val = inner
            .get(req_key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ToolError::InvalidInput(format!(
                    "attachment.{kind}.{req_key} must be a non-empty string"
                ))
            })?;
        clean_inner.insert(req_key.to_string(), Value::String(req_val.to_string()));
        if let Some(title) = inner
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            clean_inner.insert("title".to_string(), Value::String(title.to_string()));
        }
        let mut wrapper = Map::new();
        wrapper.insert(kind.to_string(), Value::Object(clean_inner));
        normalized.push(Value::Object(wrapper));
    }
    Ok(normalized)
}

fn fetch_paginated_list(
    config: &ClassroomSiteConfig,
    token: &str,
    creds: &ClassroomCredentials,
    path: &str,
    array_key: &str,
    base_query: &[(String, String)],
    http: &dyn HttpClient,
) -> Result<(Vec<Value>, bool), DispatchError> {
    let mut items = Vec::new();
    let mut page_token: Option<String> = None;
    let mut truncated = false;

    for page_idx in 0..MAX_GRADE_PAGES {
        let mut query = base_query.to_vec();
        if let Some(ref pt) = page_token {
            query.push(("pageToken".to_string(), pt.clone()));
        }
        let resp = call_api(
            config,
            token,
            creds,
            ApiRequest {
                method: "GET",
                path,
                query: &query,
                json_body: None,
            },
            http,
        )?;
        if let Some(arr) = resp.get(array_key).and_then(Value::as_array) {
            items.extend(arr.iter().cloned());
        }
        let next = resp
            .get("nextPageToken")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        match next {
            Some(tok) if page_idx + 1 < MAX_GRADE_PAGES => page_token = Some(tok),
            Some(_) => {
                truncated = true;
                break;
            }
            None => break,
        }
    }
    Ok((items, truncated))
}

fn aggregate_grades(
    course_id: &str,
    coursework_items: &[Value],
    submissions: &[Value],
    truncated: bool,
) -> Value {
    let mut cw_by_id: BTreeMap<&str, &Value> = BTreeMap::new();
    for cw in coursework_items {
        if let Some(id) = cw.get("id").and_then(Value::as_str) {
            cw_by_id.insert(id, cw);
        }
    }

    let mut total_assigned_points = 0.0_f64;
    let mut total_max_points_graded = 0.0_f64;
    let mut graded_count = 0usize;
    let mut grades = Vec::with_capacity(submissions.len());

    for sub in submissions {
        let cw_id = sub.get("courseWorkId").and_then(Value::as_str);
        let cw = cw_id.and_then(|id| cw_by_id.get(id).copied());
        let max_points = cw.and_then(|w| w.get("maxPoints")).and_then(Value::as_f64);
        let assigned_grade = sub.get("assignedGrade").and_then(Value::as_f64);
        if let Some(score) = assigned_grade {
            graded_count += 1;
            total_assigned_points += score;
            if let Some(max) = max_points {
                total_max_points_graded += max;
            }
        }
        grades.push(json!({
            "course_work_id": cw_id,
            "title": cw.and_then(|w| w.get("title")),
            "work_type": cw.and_then(|w| w.get("workType")),
            "max_points": cw.and_then(|w| w.get("maxPoints")),
            "due_date": cw.and_then(|w| w.get("dueDate")),
            "due_time": cw.and_then(|w| w.get("dueTime")),
            "course_work_state": cw.and_then(|w| w.get("state")),
            "submission_id": sub.get("id"),
            "user_id": sub.get("userId"),
            "state": sub.get("state"),
            "late": sub.get("late"),
            "assigned_grade": sub.get("assignedGrade"),
            "draft_grade": sub.get("draftGrade"),
            "alternate_link": sub.get("alternateLink"),
            "update_time": sub.get("updateTime"),
        }));
    }

    json!({
        "course_id": course_id,
        "grades": grades,
        "summary": {
            "graded_count": graded_count,
            "total_submissions": submissions.len(),
            "total_assigned_points": total_assigned_points,
            "total_max_points_graded": total_max_points_graded,
            "truncated": truncated,
        }
    })
}

fn call_json(
    config: &ClassroomSiteConfig,
    token: &str,
    creds: &ClassroomCredentials,
    req: ApiRequest<'_>,
    http: &dyn HttpClient,
) -> Result<Value, DispatchError> {
    call_api(config, token, creds, req, http).map_err(DispatchError::Classroom)
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &ClassroomSiteConfig,
    token: &str,
    creds: &ClassroomCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let value = match name {
        "get_user_profile" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default = "default_me")]
                user_id: String,
            }
            fn default_me() -> String {
                "me".to_string()
            }
            let args: Args = parse_args(arguments)?;
            let uid = require_segment(&args.user_id, "user_id")?;
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/userProfiles/{uid}"),
                    query: &[],
                    json_body: None,
                },
                http,
            )?
        }
        "list_courses" => {
            #[derive(Deserialize)]
            struct Args {
                student_id: Option<String>,
                teacher_id: Option<String>,
                #[serde(default)]
                course_states: Vec<String>,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt(&mut query, "studentId", &args.student_id);
            push_opt(&mut query, "teacherId", &args.teacher_id);
            push_multi(&mut query, "courseStates", &args.course_states);
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: "/v1/courses",
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "get_course" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}"),
                    query: &[],
                    json_body: None,
                },
                http,
            )?
        }
        "list_topics" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mut query = Vec::new();
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/topics"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "list_announcements" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                #[serde(default)]
                announcement_states: Vec<String>,
                order_by: Option<String>,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mut query = Vec::new();
            push_multi(&mut query, "announcementStates", &args.announcement_states);
            push_opt(&mut query, "orderBy", &args.order_by);
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/announcements"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "list_course_materials" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                #[serde(default)]
                material_states: Vec<String>,
                order_by: Option<String>,
                material_drive_id: Option<String>,
                material_link: Option<String>,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mut query = Vec::new();
            push_multi(
                &mut query,
                "courseWorkMaterialStates",
                &args.material_states,
            );
            push_opt(&mut query, "orderBy", &args.order_by);
            push_opt(&mut query, "materialDriveId", &args.material_drive_id);
            push_opt(&mut query, "materialLink", &args.material_link);
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/courseWorkMaterials"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "get_course_material" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                material_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mid = require_segment(&args.material_id, "material_id")?;
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/courseWorkMaterials/{mid}"),
                    query: &[],
                    json_body: None,
                },
                http,
            )?
        }
        "list_coursework" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                #[serde(default)]
                coursework_states: Vec<String>,
                order_by: Option<String>,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mut query = Vec::new();
            push_multi(&mut query, "courseWorkStates", &args.coursework_states);
            push_opt(&mut query, "orderBy", &args.order_by);
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/courseWork"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "get_coursework" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/courseWork/{wid}"),
                    query: &[],
                    json_body: None,
                },
                http,
            )?
        }
        "list_submissions" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                #[serde(default = "default_dash")]
                coursework_id: String,
                user_id: Option<String>,
                #[serde(default)]
                states: Vec<String>,
                late: Option<String>,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            fn default_dash() -> String {
                "-".to_string()
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let mut query = Vec::new();
            push_opt(&mut query, "userId", &args.user_id);
            push_multi(&mut query, "states", &args.states);
            push_opt(&mut query, "late", &args.late);
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/courseWork/{wid}/studentSubmissions"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "get_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let sid = require_segment(&args.submission_id, "submission_id")?;
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/courseWork/{wid}/studentSubmissions/{sid}"),
                    query: &[],
                    json_body: None,
                },
                http,
            )?
        }
        "list_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                user_id: Option<String>,
                page_size: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let raw_cid = require_non_empty(&args.course_id, "course_id")?;
            let cid = require_segment(raw_cid, "course_id")?;

            let mut cw_query = Vec::new();
            push_page_size(&mut cw_query, args.page_size)?;
            let (coursework_items, cw_truncated) = fetch_paginated_list(
                config,
                token,
                creds,
                &format!("/v1/courses/{cid}/courseWork"),
                "courseWork",
                &cw_query,
                http,
            )?;

            let mut sub_query = Vec::new();
            push_opt(&mut sub_query, "userId", &args.user_id);
            push_page_size(&mut sub_query, args.page_size)?;
            let (submissions, sub_truncated) = fetch_paginated_list(
                config,
                token,
                creds,
                &format!("/v1/courses/{cid}/courseWork/-/studentSubmissions"),
                "studentSubmissions",
                &sub_query,
                http,
            )?;

            aggregate_grades(
                raw_cid,
                &coursework_items,
                &submissions,
                cw_truncated || sub_truncated,
            )
        }
        "list_teachers" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mut query = Vec::new();
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/teachers"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "list_students" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let mut query = Vec::new();
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: &format!("/v1/courses/{cid}/students"),
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "list_invitations" => {
            #[derive(Deserialize)]
            struct Args {
                user_id: Option<String>,
                course_id: Option<String>,
                page_size: Option<u32>,
                page_token: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt(&mut query, "userId", &args.user_id);
            push_opt(&mut query, "courseId", &args.course_id);
            push_page_size(&mut query, args.page_size)?;
            push_opt(&mut query, "pageToken", &args.page_token);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "GET",
                    path: "/v1/invitations",
                    query: &query,
                    json_body: None,
                },
                http,
            )?
        }
        "turn_in_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let sid = require_segment(&args.submission_id, "submission_id")?;
            let body = json!({});
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!(
                        "/v1/courses/{cid}/courseWork/{wid}/studentSubmissions/{sid}:turnIn"
                    ),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "reclaim_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let sid = require_segment(&args.submission_id, "submission_id")?;
            let body = json!({});
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!(
                        "/v1/courses/{cid}/courseWork/{wid}/studentSubmissions/{sid}:reclaim"
                    ),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "modify_submission_attachments" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
                submission_id: String,
                add_attachments: Vec<Value>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let sid = require_segment(&args.submission_id, "submission_id")?;
            let attachments = validate_attachments(args.add_attachments)?;
            let body = json!({ "addAttachments": attachments });
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!(
                        "/v1/courses/{cid}/courseWork/{wid}/studentSubmissions/{sid}:modifyAttachments"
                    ),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "patch_submission_grade" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
                submission_id: String,
                assigned_grade: Option<f64>,
                draft_grade: Option<f64>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let sid = require_segment(&args.submission_id, "submission_id")?;
            let mut mask_fields = Vec::new();
            let mut body_map = Map::new();
            if let Some(grade) = args.assigned_grade {
                if !grade.is_finite() {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'assigned_grade' must be a finite number".into(),
                    )));
                }
                mask_fields.push("assignedGrade");
                body_map.insert("assignedGrade".to_string(), json!(grade));
            }
            if let Some(grade) = args.draft_grade {
                if !grade.is_finite() {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'draft_grade' must be a finite number".into(),
                    )));
                }
                mask_fields.push("draftGrade");
                body_map.insert("draftGrade".to_string(), json!(grade));
            }
            if mask_fields.is_empty() {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "at least one of 'assigned_grade' or 'draft_grade' is required".into(),
                )));
            }
            let query = vec![("updateMask".to_string(), mask_fields.join(","))];
            let body = Value::Object(body_map);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "PATCH",
                    path: &format!("/v1/courses/{cid}/courseWork/{wid}/studentSubmissions/{sid}"),
                    query: &query,
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "return_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                coursework_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let wid = require_segment(&args.coursework_id, "coursework_id")?;
            let sid = require_segment(&args.submission_id, "submission_id")?;
            let body = json!({});
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!(
                        "/v1/courses/{cid}/courseWork/{wid}/studentSubmissions/{sid}:return"
                    ),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "create_announcement" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                text: String,
                state: Option<String>,
                materials: Option<Vec<Value>>,
                scheduled_time: Option<String>,
                assignee_mode: Option<String>,
                individual_students_options: Option<Value>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let text = require_non_empty(&args.text, "text")?;
            let mut body_map = Map::new();
            body_map.insert("text".to_string(), Value::String(text.to_string()));
            insert_opt_str(&mut body_map, "state", args.state);
            if let Some(materials) = args.materials {
                body_map.insert("materials".to_string(), Value::Array(materials));
            }
            insert_opt_str(&mut body_map, "scheduledTime", args.scheduled_time);
            insert_opt_str(&mut body_map, "assigneeMode", args.assignee_mode);
            insert_opt_value(
                &mut body_map,
                "individualStudentsOptions",
                args.individual_students_options,
            );
            let body = Value::Object(body_map);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!("/v1/courses/{cid}/announcements"),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "create_coursework" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                title: String,
                description: Option<String>,
                #[serde(default = "default_assignment")]
                work_type: String,
                state: Option<String>,
                max_points: Option<f64>,
                topic_id: Option<String>,
                due_date: Option<Value>,
                due_time: Option<Value>,
                materials: Option<Vec<Value>>,
                scheduled_time: Option<String>,
                submission_modification_mode: Option<String>,
                assignee_mode: Option<String>,
                multiple_choice_question: Option<Value>,
            }
            fn default_assignment() -> String {
                "ASSIGNMENT".to_string()
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let title = require_non_empty(&args.title, "title")?;
            let work_type = require_non_empty(&args.work_type, "work_type")?;
            let mut body_map = Map::new();
            body_map.insert("title".to_string(), Value::String(title.to_string()));
            body_map.insert("workType".to_string(), Value::String(work_type.to_string()));
            insert_opt_str(&mut body_map, "description", args.description);
            insert_opt_str(&mut body_map, "state", args.state);
            if let Some(points) = args.max_points {
                if !points.is_finite() || points < 0.0 {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'max_points' must be a finite non-negative number".into(),
                    )));
                }
                body_map.insert("maxPoints".to_string(), json!(points));
            }
            insert_opt_str(&mut body_map, "topicId", args.topic_id);
            insert_opt_value(&mut body_map, "dueDate", args.due_date);
            insert_opt_value(&mut body_map, "dueTime", args.due_time);
            if let Some(materials) = args.materials {
                body_map.insert("materials".to_string(), Value::Array(materials));
            }
            insert_opt_str(&mut body_map, "scheduledTime", args.scheduled_time);
            insert_opt_str(
                &mut body_map,
                "submissionModificationMode",
                args.submission_modification_mode,
            );
            insert_opt_str(&mut body_map, "assigneeMode", args.assignee_mode);
            insert_opt_value(
                &mut body_map,
                "multipleChoiceQuestion",
                args.multiple_choice_question,
            );
            let body = Value::Object(body_map);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!("/v1/courses/{cid}/courseWork"),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "create_course_material" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                title: String,
                description: Option<String>,
                state: Option<String>,
                topic_id: Option<String>,
                materials: Option<Vec<Value>>,
                scheduled_time: Option<String>,
                assignee_mode: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let title = require_non_empty(&args.title, "title")?;
            let mut body_map = Map::new();
            body_map.insert("title".to_string(), Value::String(title.to_string()));
            insert_opt_str(&mut body_map, "description", args.description);
            insert_opt_str(&mut body_map, "state", args.state);
            insert_opt_str(&mut body_map, "topicId", args.topic_id);
            if let Some(materials) = args.materials {
                body_map.insert("materials".to_string(), Value::Array(materials));
            }
            insert_opt_str(&mut body_map, "scheduledTime", args.scheduled_time);
            insert_opt_str(&mut body_map, "assigneeMode", args.assignee_mode);
            let body = Value::Object(body_map);
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!("/v1/courses/{cid}/courseWorkMaterials"),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "create_topic" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                name: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = require_segment(&args.course_id, "course_id")?;
            let topic_name = require_non_empty(&args.name, "name")?;
            let body = json!({ "name": topic_name });
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!("/v1/courses/{cid}/topics"),
                    query: &[],
                    json_body: Some(&body),
                },
                http,
            )?
        }
        "accept_invitation" => {
            #[derive(Deserialize)]
            struct Args {
                invitation_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let iid = require_segment(&args.invitation_id, "invitation_id")?;
            let body = json!({});
            call_json(
                config,
                token,
                creds,
                ApiRequest {
                    method: "POST",
                    path: &format!("/v1/invitations/{iid}:accept"),
                    query: &[],
                    json_body: Some(&body),
                },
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
