use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::html::{
    HtmlForm, extract_forms, parse_announcements, parse_assessment_detail, parse_course_contents,
    parse_courses, parse_grades, parse_material_detail, parse_message_detail, parse_messages,
    parse_report_detail, parse_user_info,
};
use crate::webclass::{
    HttpClient, MultipartFile, SiteSlot, WebClassConfig, WebClassCredentials, WebClassError,
    WebClassMultiConfig, WebClassSession, base64_decode, percent_encode, resolve_url,
};

#[derive(Debug, Deserialize)]
struct NameValueArg {
    name: String,
    value: String,
}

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
                "description": "Target WebClass site alias or slot from list_sites; defaults to default_site."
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

fn nv_array_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "value": { "type": "string" }
            },
            "required": ["name", "value"]
        }
    })
}

pub fn list_tools() -> Vec<ToolDef> {
    let empty_obj = json!({ "type": "object", "properties": {} });
    vec![
        // --- 16 read tools ---
        tool_def(
            "list_sites",
            "登録済みサイトの一覧",
            "Lists configured WebClass site slots, aliases, hosts, default marker, and auth mode without exposing secrets or URL paths.",
            empty_obj.clone(),
            read_annotations(false),
        ),
        tool_def(
            "get_user_info",
            "ユーザー情報の確認",
            "Fetches authenticated WebClass user metadata via REST API (/users/me) or home page HTML.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "use_api": { "type": "boolean" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_courses",
            "履修中のコース一覧",
            "Lists enrolled WebClass courses via REST API (/courses) or dashboard HTML.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "use_api": { "type": "boolean" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_announcements",
            "お知らせ一覧",
            "Lists announcements from the WebClass dashboard or a specific course page.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_course_contents",
            "コース内容の確認",
            "Fetches all materials, reports, quizzes, and surveys in a WebClass course.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "use_api": { "type": "boolean" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_course_materials",
            "教材一覧",
            "Lists textbook and downloadable material entries in a WebClass course.",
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
            "get_material_content",
            "教材の内容取得",
            "Fetches a WebClass material page, following same-host frames (e.g. txtbk_frame.php) and listing attachments.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_reports",
            "レポート課題一覧",
            "Lists report assignment items in a WebClass course.",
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
            "get_report_detail",
            "レポート課題の詳細",
            "Fetches report instructions, deadline, submission status, attachments, and form fields (following same-host frames).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_quizzes",
            "小テスト一覧",
            "Lists quiz/test items in a WebClass course.",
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
            "get_quiz_detail",
            "小テストの詳細",
            "Fetches quiz details, question fields, options, and form metadata (following same-host frames such as qstn_frame.php).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_surveys",
            "アンケート一覧",
            "Lists survey/questionnaire items in a WebClass course.",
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
            "get_survey_detail",
            "アンケートの詳細",
            "Fetches survey questions, options, status, and form metadata (following same-host frames).",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_grades",
            "成績の確認",
            "Fetches grades/scores. Uses WebClass REST API (/contents/{id}/scores or /courses/{id}/scores) when api_token is configured unless use_api is false.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "use_api": { "type": "boolean" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_messages",
            "メッセージ一覧",
            "Lists WebClass messages in inbox, sent, or all folders.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "default": "inbox" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_message_detail",
            "メッセージの詳細",
            "Fetches a WebClass message body, attachments, and reply form metadata.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "message_id": { "type": "string" },
                    "url": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        // --- 8 write tools (default_policy: ask) ---
        tool_def(
            "save_report_draft",
            "レポートの下書きを保存",
            "Saves a report draft without finalizing submission.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "text": { "type": "string" },
                    "extra_fields": nv_array_schema()
                },
                "required": ["text"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "submit_report",
            "レポートを提出",
            "Submits a report with optional text and optional base64-encoded file attachment via multipart/form-data.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "text": { "type": "string" },
                    "filename": { "type": "string" },
                    "filecontent_base64": { "type": "string" },
                    "content_type": { "type": "string" },
                    "extra_fields": nv_array_schema()
                }
            })),
            write_annotations(true),
        ),
        tool_def(
            "upload_report_file",
            "レポートにファイルを添付",
            "Uploads a base64-encoded file attachment to a WebClass report form via multipart/form-data.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "filename": { "type": "string" },
                    "filecontent_base64": { "type": "string" },
                    "content_type": { "type": "string" },
                    "field_name": { "type": "string" }
                },
                "required": ["filename", "filecontent_base64"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "start_quiz",
            "小テストを開始",
            "Starts a WebClass quiz attempt and returns the initial question page.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "password": { "type": "string" },
                    "extra_fields": nv_array_schema()
                }
            })),
            write_annotations(false),
        ),
        tool_def(
            "save_quiz_answers",
            "小テストの解答を保存",
            "Saves in-progress answers for an active WebClass quiz.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "answers": nv_array_schema(),
                    "page": { "type": "integer", "minimum": 0 },
                    "extra_fields": nv_array_schema()
                },
                "required": ["answers"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "finish_quiz",
            "小テストを終了して提出",
            "Submits answers and finishes a WebClass quiz attempt for grading.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "answers": nv_array_schema(),
                    "confirm": { "type": "boolean", "default": true },
                    "extra_fields": nv_array_schema()
                }
            })),
            write_annotations(true),
        ),
        tool_def(
            "submit_survey",
            "アンケートの回答を送信",
            "Submits answers to a WebClass survey.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "contents_id": { "type": "string" },
                    "url": { "type": "string" },
                    "answers": nv_array_schema(),
                    "extra_fields": nv_array_schema()
                },
                "required": ["answers"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "send_message",
            "メッセージを送信",
            "Sends a new WebClass message or replies to an existing message.",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "to": { "type": "string" },
                    "subject": { "type": "string" },
                    "body": { "type": "string" },
                    "course_id": { "type": "string" },
                    "reply_to_id": { "type": "string" },
                    "url": { "type": "string" },
                    "extra_fields": nv_array_schema()
                },
                "required": ["to", "subject", "body"]
            })),
            write_annotations(true),
        ),
    ]
}

pub fn map_webclass_error(err: WebClassError) -> ToolError {
    match err {
        WebClassError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        WebClassError::InvalidConfig(msg) => ToolError::InvalidInput(msg.to_string()),
        WebClassError::InvalidSite(msg) | WebClassError::InvalidInput(msg) => {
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

/// Returns sanitized site metadata without cookies, usernames, passwords, API tokens, or URL paths.
pub fn list_sites_result(
    config: &WebClassMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> WebClassCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config.configured_sites().map_err(map_webclass_error)?;
    let default_slot = config.resolve_site(None).map_err(map_webclass_error)?.slot;
    let default_id = config
        .default_site_identifier()
        .map_err(map_webclass_error)?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(map_webclass_error)?;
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
    config: &WebClassMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> WebClassCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(map_webclass_error)?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

enum DispatchError {
    Tool(ToolError),
    WebClass(WebClassError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<WebClassError> for DispatchError {
    fn from(err: WebClassError) -> Self {
        Self::WebClass(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::WebClass(err) => map_webclass_error(err),
        }
    }
}

fn is_read_only_tool(name: &str) -> bool {
    list_tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.annotations.read_only)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn should_use_rest_api(
    name: &str,
    arguments: &str,
    creds: &WebClassCredentials,
) -> Result<bool, ToolError> {
    if !matches!(
        name,
        "get_user_info" | "list_courses" | "get_course_contents" | "get_grades"
    ) {
        return Ok(false);
    }
    let trimmed = if arguments.trim().is_empty() {
        "{}"
    } else {
        arguments
    };
    let parsed: Value = serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))?;
    let explicit = parsed.get("use_api").and_then(Value::as_bool);
    match explicit {
        Some(true) => Ok(true),
        Some(false) => Ok(false),
        None => Ok(creds.api_token_str().is_some()
            && (!creds.has_html_credentials() || name == "get_grades")),
    }
}

pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &WebClassConfig,
    creds: &WebClassCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if !list_tools().iter().any(|t| t.name == name) {
        return Err(ToolError::InvalidInput(format!("unknown tool: {name}")));
    }
    let session = WebClassSession::new(config, creds).map_err(map_webclass_error)?;

    if should_use_rest_api(name, arguments, creds)? {
        return dispatch_api_tool(name, arguments, &session, http)
            .map_err(DispatchError::into_tool_error);
    }

    let token_creds = TokenCredentials::new(
        session.static_cookie_marker(),
        session.has_password_credentials(),
    );
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |_tok| dispatch_html_tool(name, arguments, &session, http),
        |err| match err {
            DispatchError::WebClass(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || {
            session
                .login_with_password(http)
                .map_err(DispatchError::WebClass)
        },
    )
    .map_err(DispatchError::into_tool_error)
}

fn dispatch_api_tool(
    name: &str,
    arguments: &str,
    session: &WebClassSession,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let value = match name {
        "get_user_info" => {
            let data = session.api_get_json(http, "users/me")?;
            json!({ "source": "rest_api", "user": data })
        }
        "list_courses" => {
            let data = session.api_get_json(http, "courses")?;
            json!({ "source": "rest_api", "courses": data })
        }
        "get_course_contents" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!("courses/{}/contents", percent_encode(&args.course_id));
            let data = session.api_get_json(http, &path)?;
            json!({ "source": "rest_api", "course_id": args.course_id, "contents": data })
        }
        "get_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = if let Some(ref cid) = args.contents_id {
                format!("contents/{}/scores", percent_encode(cid))
            } else if let Some(ref course_id) = args.course_id {
                format!("courses/{}/scores", percent_encode(course_id))
            } else {
                "scores".to_string()
            };
            let data = session.api_get_json(http, &path)?;
            json!({
                "source": "rest_api",
                "course_id": args.course_id,
                "contents_id": args.contents_id,
                "scores": data
            })
        }
        _ => {
            return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
                "tool '{name}' does not support REST API mode"
            ))));
        }
    };
    Ok(text_result(value.to_string()))
}

fn resolve_target_url(
    session: &WebClassSession,
    course_id: Option<&str>,
    contents_id: Option<&str>,
    url: Option<&str>,
    fallback_page: &str,
) -> Result<String, WebClassError> {
    if let Some(u) = url.map(str::trim).filter(|s| !s.is_empty()) {
        return session.validate_same_host_url(u);
    }
    if let Some(cid) = contents_id.map(str::trim).filter(|s| !s.is_empty()) {
        let query = if let Some(course) = course_id.map(str::trim).filter(|s| !s.is_empty()) {
            format!(
                "{fallback_page}?course_id={}&contents_id={}",
                percent_encode(course),
                percent_encode(cid)
            )
        } else {
            format!("{fallback_page}?contents_id={}", percent_encode(cid))
        };
        return Ok(session.root_endpoint(&query));
    }
    if let Some(course) = course_id.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(session.course_url(course));
    }
    Err(WebClassError::InvalidInput(
        "specify 'url' or 'contents_id' (and optionally 'course_id')".into(),
    ))
}

fn upsert_field(fields: &mut Vec<(String, String)>, name: String, value: String) {
    if let Some(existing) = fields.iter_mut().find(|(k, _)| k == &name) {
        existing.1 = value;
    } else {
        fields.push((name, value));
    }
}

fn merge_extra_fields(fields: &mut Vec<(String, String)>, extras: Vec<NameValueArg>) {
    for kv in extras {
        upsert_field(fields, kv.name, kv.value);
    }
}

fn form_action_url(
    session: &WebClassSession,
    page_url: &str,
    form: Option<&HtmlForm>,
) -> Result<String, WebClassError> {
    let raw = match form {
        Some(f) if !f.action.trim().is_empty() => resolve_url(page_url, &f.action)?,
        _ => page_url.to_string(),
    };
    session.validate_same_host_url(&raw)
}

fn base_form_fields(session: &WebClassSession, form: Option<&HtmlForm>) -> Vec<(String, String)> {
    let mut fields = form.map(HtmlForm::hidden_fields).unwrap_or_default();
    if let Some(tok) = session.acs_token()
        && !fields.iter().any(|(k, _)| k.eq_ignore_ascii_case("acs_"))
    {
        fields.push(("acs_".to_string(), tok));
    }
    fields
}

fn dispatch_html_tool(
    name: &str,
    arguments: &str,
    session: &WebClassSession,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let value = match name {
        "get_user_info" => {
            let page = session.get_page(http, &session.root_endpoint("index.php"), false)?;
            let info = parse_user_info(&page.html, session.acs_token().is_some());
            serde_json::to_value(info).map_err(|_| WebClassError::Decode)?
        }
        "list_courses" => {
            let page = session.get_page(http, &session.root_endpoint("index.php"), false)?;
            let courses = parse_courses(&page.html);
            json!({ "source": "html", "courses": courses })
        }
        "list_announcements" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target = match args
                .course_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(cid) => session.course_url(cid),
                None => session.root_endpoint("index.php"),
            };
            let page = session.get_page(http, &target, false)?;
            let announcements = parse_announcements(&page.html);
            json!({ "announcements": announcements, "source_url": page.url })
        }
        "get_course_contents" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let page = session.get_page(http, &session.course_url(&args.course_id), false)?;
            let items = parse_course_contents(&page.html);
            json!({
                "source": "html",
                "course_id": args.course_id,
                "contents": items,
            })
        }
        "list_course_materials" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let page = session.get_page(http, &session.course_url(&args.course_id), false)?;
            let materials: Vec<_> = parse_course_contents(&page.html)
                .into_iter()
                .filter(|i| i.kind == "material")
                .collect();
            json!({ "course_id": args.course_id, "materials": materials })
        }
        "get_material_content" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "txtbk_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let detail = parse_material_detail(&page.html, &page.url, page.frames_followed);
            serde_json::to_value(detail).map_err(|_| WebClassError::Decode)?
        }
        "list_reports" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let page = session.get_page(http, &session.course_url(&args.course_id), false)?;
            let reports: Vec<_> = parse_course_contents(&page.html)
                .into_iter()
                .filter(|i| i.kind == "report")
                .collect();
            json!({ "course_id": args.course_id, "reports": reports })
        }
        "get_report_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "do_contents.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let detail = parse_report_detail(&page.html, &page.url, page.frames_followed);
            serde_json::to_value(detail).map_err(|_| WebClassError::Decode)?
        }
        "list_quizzes" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let page = session.get_page(http, &session.course_url(&args.course_id), false)?;
            let quizzes: Vec<_> = parse_course_contents(&page.html)
                .into_iter()
                .filter(|i| i.kind == "quiz")
                .collect();
            json!({ "course_id": args.course_id, "quizzes": quizzes })
        }
        "get_quiz_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "qstn_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let detail = parse_assessment_detail(&page.html, &page.url, page.frames_followed);
            serde_json::to_value(detail).map_err(|_| WebClassError::Decode)?
        }
        "list_surveys" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let page = session.get_page(http, &session.course_url(&args.course_id), false)?;
            let surveys: Vec<_> = parse_course_contents(&page.html)
                .into_iter()
                .filter(|i| i.kind == "survey")
                .collect();
            json!({ "course_id": args.course_id, "surveys": surveys })
        }
        "get_survey_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "qstn_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let detail = parse_assessment_detail(&page.html, &page.url, page.frames_followed);
            serde_json::to_value(detail).map_err(|_| WebClassError::Decode)?
        }
        "get_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target = match (
                args.course_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                args.contents_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) {
                (Some(cid), Some(ctid)) => session.root_endpoint(&format!(
                    "score.php?course_id={}&contents_id={}",
                    percent_encode(cid),
                    percent_encode(ctid)
                )),
                (Some(cid), None) => {
                    session.root_endpoint(&format!("score.php?course_id={}", percent_encode(cid)))
                }
                (None, Some(ctid)) => session
                    .root_endpoint(&format!("score.php?contents_id={}", percent_encode(ctid))),
                (None, None) => session.root_endpoint("score.php"),
            };
            let page = session.get_page(http, &target, false)?;
            let grades = parse_grades(&page.html);
            json!({ "source": "html", "grades": grades, "source_url": page.url })
        }
        "list_messages" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default = "default_inbox")]
                folder: String,
            }
            fn default_inbox() -> String {
                "inbox".into()
            }
            let args: Args = parse_args(arguments)?;
            let folder_q = percent_encode(&args.folder);
            let page = session.get_page(
                http,
                &session.root_endpoint(&format!("msg_list.php?folder={folder_q}")),
                false,
            )?;
            let messages = parse_messages(&page.html);
            json!({ "folder": args.folder, "messages": messages, "source_url": page.url })
        }
        "get_message_detail" => {
            #[derive(Deserialize)]
            struct Args {
                message_id: Option<String>,
                url: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let target =
                if let Some(u) = args.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    session.validate_same_host_url(u)?
                } else if let Some(mid) = args
                    .message_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    session.root_endpoint(&format!("msg_view.php?id={}", percent_encode(mid)))
                } else {
                    return Err(DispatchError::WebClass(WebClassError::InvalidInput(
                        "specify 'message_id' or 'url'".into(),
                    )));
                };
            let page = session.get_page(http, &target, false)?;
            let detail = parse_message_detail(&page.html, &page.url);
            serde_json::to_value(detail).map_err(|_| WebClassError::Decode)?
        }
        // --- 8 write tools ---
        "save_report_draft" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                text: String,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "do_contents.php",
            )?;
            // Pre-dispatch GET: retries allowed on SessionExpired.
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms.first();
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            let text_field = form
                .and_then(HtmlForm::find_textarea_name)
                .unwrap_or_else(|| "answer".to_string());
            upsert_field(&mut fields, text_field, args.text);
            if let Some((btn_name, btn_val)) =
                form.and_then(|f| f.find_submit_matching(&["draft", "一時保存", "下書き", "save"]))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "draft".to_string(), "1".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);
            let posted = session.post_form_final(http, &action_url, &fields)?;
            let detail = parse_report_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "save_report_draft", "result": detail })
        }
        "submit_report" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                text: Option<String>,
                filename: Option<String>,
                filecontent_base64: Option<String>,
                content_type: Option<String>,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let decoded_file = match (&args.filename, &args.filecontent_base64) {
                (Some(fname), Some(b64)) => {
                    if fname.trim().is_empty() {
                        return Err(DispatchError::WebClass(WebClassError::InvalidInput(
                            "filename must not be empty".into(),
                        )));
                    }
                    Some((fname.trim().to_string(), base64_decode(b64)?))
                }
                (None, None) => None,
                _ => {
                    return Err(DispatchError::WebClass(WebClassError::InvalidInput(
                        "both 'filename' and 'filecontent_base64' must be provided together".into(),
                    )));
                }
            };
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "do_contents.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms
                .iter()
                .find(|f| f.find_file_input_name().is_some() || f.find_textarea_name().is_some())
                .or_else(|| forms.first());
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            if let Some(text) = args.text {
                let text_field = form
                    .and_then(HtmlForm::find_textarea_name)
                    .unwrap_or_else(|| "answer".to_string());
                upsert_field(&mut fields, text_field, text);
            }
            if let Some((btn_name, btn_val)) = form
                .and_then(|f| f.find_submit_matching(&["submit", "提出", "送信"]))
                .or_else(|| form.and_then(HtmlForm::first_named_submit))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "submit".to_string(), "提出".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);

            let is_multipart = decoded_file.is_some()
                || form.is_some_and(|f| f.enctype.to_ascii_lowercase().contains("multipart"));
            let posted = if is_multipart {
                let file_field = form
                    .and_then(HtmlForm::find_file_input_name)
                    .unwrap_or_else(|| "file".to_string());
                let ct = args
                    .content_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                let mp_file = decoded_file.as_ref().map(|(fname, bytes)| MultipartFile {
                    field_name: &file_field,
                    filename: fname,
                    content_type: ct,
                    data: bytes,
                });
                session.post_multipart_final(http, &action_url, &fields, mp_file)?
            } else {
                session.post_form_final(http, &action_url, &fields)?
            };
            let detail = parse_report_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "submit_report", "multipart": is_multipart, "result": detail })
        }
        "upload_report_file" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                filename: String,
                filecontent_base64: String,
                content_type: Option<String>,
                field_name: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            if args.filename.trim().is_empty() {
                return Err(DispatchError::WebClass(WebClassError::InvalidInput(
                    "filename must not be empty".into(),
                )));
            }
            let bytes = base64_decode(&args.filecontent_base64)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "do_contents.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms
                .iter()
                .find(|f| f.find_file_input_name().is_some())
                .or_else(|| forms.first());
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            if let Some((btn_name, btn_val)) =
                form.and_then(|f| f.find_submit_matching(&["upload", "添付", "アップロード"]))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            }
            let file_field = args
                .field_name
                .filter(|s| !s.trim().is_empty())
                .or_else(|| form.and_then(HtmlForm::find_file_input_name))
                .unwrap_or_else(|| "file".to_string());
            let ct = args
                .content_type
                .as_deref()
                .unwrap_or("application/octet-stream");
            let mp_file = MultipartFile {
                field_name: &file_field,
                filename: args.filename.trim(),
                content_type: ct,
                data: &bytes,
            };
            let posted = session.post_multipart_final(http, &action_url, &fields, Some(mp_file))?;
            let detail = parse_report_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "upload_report_file", "filename": args.filename.trim(), "size_bytes": bytes.len(), "result": detail })
        }
        "start_quiz" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                password: Option<String>,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "qstn_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms.first();
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            if let Some(pw) = args.password {
                let pw_field = form
                    .and_then(HtmlForm::find_password_input_name)
                    .unwrap_or_else(|| "password".to_string());
                upsert_field(&mut fields, pw_field, pw);
            }
            if let Some((btn_name, btn_val)) = form
                .and_then(|f| f.find_submit_matching(&["start", "開始", "受験"]))
                .or_else(|| form.and_then(HtmlForm::first_named_submit))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "start".to_string(), "開始".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);
            let posted = session.post_form_final(http, &action_url, &fields)?;
            let detail = parse_assessment_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "start_quiz", "result": detail })
        }
        "save_quiz_answers" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                answers: Vec<NameValueArg>,
                page: Option<u32>,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "qstn_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms.first();
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            if let Some(pg) = args.page {
                upsert_field(&mut fields, "page".to_string(), pg.to_string());
            }
            merge_extra_fields(&mut fields, args.answers);
            if let Some((btn_name, btn_val)) =
                form.and_then(|f| f.find_submit_matching(&["save", "一時保存", "保存"]))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "save".to_string(), "1".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);
            let posted = session.post_form_final(http, &action_url, &fields)?;
            let detail = parse_assessment_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "save_quiz_answers", "result": detail })
        }
        "finish_quiz" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                #[serde(default)]
                answers: Vec<NameValueArg>,
                #[serde(default = "default_true")]
                confirm: bool,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "qstn_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms.first();
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            merge_extra_fields(&mut fields, args.answers);
            upsert_field(
                &mut fields,
                "confirm".to_string(),
                if args.confirm { "1" } else { "0" }.to_string(),
            );
            if let Some((btn_name, btn_val)) = form
                .and_then(|f| f.find_submit_matching(&["finish", "grade", "提出", "採点", "終了"]))
                .or_else(|| form.and_then(HtmlForm::first_named_submit))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "finish".to_string(), "1".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);
            let posted = session.post_form_final(http, &action_url, &fields)?;
            let detail = parse_assessment_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "finish_quiz", "result": detail })
        }
        "submit_survey" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                contents_id: Option<String>,
                url: Option<String>,
                answers: Vec<NameValueArg>,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let target = resolve_target_url(
                session,
                args.course_id.as_deref(),
                args.contents_id.as_deref(),
                args.url.as_deref(),
                "qstn_frame.php",
            )?;
            let page = session.get_page(http, &target, true)?;
            let forms = extract_forms(&page.html);
            let form = forms.first();
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            merge_extra_fields(&mut fields, args.answers);
            if let Some((btn_name, btn_val)) = form
                .and_then(|f| f.find_submit_matching(&["submit", "送信", "回答", "提出"]))
                .or_else(|| form.and_then(HtmlForm::first_named_submit))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "submit".to_string(), "送信".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);
            let posted = session.post_form_final(http, &action_url, &fields)?;
            let detail = parse_assessment_detail(&posted.html, &posted.url, Vec::new());
            json!({ "ok": true, "action": "submit_survey", "result": detail })
        }
        "send_message" => {
            #[derive(Deserialize)]
            struct Args {
                to: String,
                subject: String,
                body: String,
                course_id: Option<String>,
                reply_to_id: Option<String>,
                url: Option<String>,
                #[serde(default)]
                extra_fields: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let target = if let Some(u) =
                args.url.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                session.validate_same_host_url(u)?
            } else if let Some(rid) = args
                .reply_to_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                session.root_endpoint(&format!("msg_view.php?id={}", percent_encode(rid)))
            } else if let Some(cid) = args
                .course_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                session.root_endpoint(&format!("send_msg.php?course_id={}", percent_encode(cid)))
            } else {
                session.root_endpoint("send_msg.php")
            };
            let page = session.get_page(http, &target, false)?;
            let forms = extract_forms(&page.html);
            let form = forms.first();
            let action_url = form_action_url(session, &page.url, form)?;
            let mut fields = base_form_fields(session, form);
            let to_field = form
                .and_then(|f| f.find_field_name(&["to", "recipient", "to_user", "userid"]))
                .unwrap_or_else(|| "to".to_string());
            let subj_field = form
                .and_then(|f| f.find_field_name(&["subject", "title"]))
                .unwrap_or_else(|| "subject".to_string());
            let body_field = form
                .and_then(HtmlForm::find_textarea_name)
                .unwrap_or_else(|| "body".to_string());
            upsert_field(&mut fields, to_field, args.to);
            upsert_field(&mut fields, subj_field, args.subject);
            upsert_field(&mut fields, body_field, args.body);
            if let Some((btn_name, btn_val)) = form
                .and_then(|f| f.find_submit_matching(&["send", "送信", "submit"]))
                .or_else(|| form.and_then(HtmlForm::first_named_submit))
            {
                upsert_field(&mut fields, btn_name, btn_val);
            } else {
                upsert_field(&mut fields, "send".to_string(), "送信".to_string());
            }
            merge_extra_fields(&mut fields, args.extra_fields);
            let posted = session.post_form_final(http, &action_url, &fields)?;
            let detail = parse_message_detail(&posted.html, &posted.url);
            json!({ "ok": true, "action": "send_message", "result": detail })
        }
        other => {
            return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
                "unknown tool: {other}"
            ))));
        }
    };
    Ok(text_result(value.to_string()))
}
