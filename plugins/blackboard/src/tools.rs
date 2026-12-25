use serde::Deserialize;
use serde_json::{Map, Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::blackboard::{
    ApiSession, BlackboardConfig, BlackboardCredentials, BlackboardError, BlackboardMultiConfig,
    HttpClient, SiteSlot, acquire_oauth_token, base64_decode, build_multipart_file,
    encode_path_segment,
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
                "description": "対象の Blackboard サイト呼び名またはスロット名（省略時は default_site）"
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
        // --- 17 read tools (default_policy: allow) ---
        tool_def(
            "list_sites",
            "登録済みサイトの一覧",
            "設定済み Blackboard サイトのスロット・呼び名・ホスト名・既定フラグ・認証方式を秘密情報や URL パスなしで返します。",
            empty_obj.clone(),
            read_annotations(false),
        ),
        tool_def(
            "get_current_user",
            "現在のユーザー情報",
            "認証済みユーザー自身の Blackboard プロフィール情報を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "fields": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_courses",
            "履修中のコース一覧",
            "指定ユーザー（省略時は me）のコース所属一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "user_id": { "type": "string", "default": "me" },
                    "role": { "type": "string" },
                    "availability": { "type": "string" },
                    "expand": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_course",
            "コース情報の取得",
            "指定された course_id のコース詳細情報（v3 API）を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "expand": { "type": "string" },
                    "fields": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_course_contents",
            "コースコンテンツ一覧",
            "コース内のルートコンテンツ一覧を取得します。content_id を指定すると子コンテンツ（/children）を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "content_id": { "type": "string" },
                    "recursive": { "type": "boolean" },
                    "reviewable": { "type": "boolean" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_content_detail",
            "コンテンツ詳細の取得",
            "指定したコースコンテンツ項目の詳細を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "content_id": { "type": "string" },
                    "fields": { "type": "string" }
                },
                "required": ["course_id", "content_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_content_attachments",
            "コンテンツ添付ファイル一覧",
            "指定したコースコンテンツに添付されたファイル一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "content_id": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id", "content_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_gradebook_columns",
            "評定項目一覧",
            "コースの評定表カラム（課題・テスト等）一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "content_id": { "type": "string" },
                    "display_name": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_gradebook_column",
            "評定項目の詳細",
            "指定した評定表カラムの詳細を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "column_id": { "type": "string" },
                    "fields": { "type": "string" }
                },
                "required": ["course_id", "column_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_attempts",
            "課題提出・試行一覧",
            "指定した評定表カラムの提出・試行一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "column_id": { "type": "string" },
                    "user_id": { "type": "string" },
                    "attempt_statuses": { "type": "string" },
                    "created": { "type": "string" },
                    "modified": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id", "column_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_attempt",
            "課題提出・試行の詳細",
            "指定した提出・試行の詳細情報を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "column_id": { "type": "string" },
                    "attempt_id": { "type": "string" },
                    "fields": { "type": "string" }
                },
                "required": ["course_id", "column_id", "attempt_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_user_grades",
            "ユーザー成績の取得",
            "指定コースにおける指定ユーザー（省略時は me）の成績一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "user_id": { "type": "string", "default": "me" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_announcements",
            "お知らせ一覧",
            "システム全体または指定コース（course_id 指定時）のお知らせ一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_discussions",
            "ディスカッション一覧",
            "指定コースのディスカッション一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_discussion_messages",
            "ディスカッション投稿一覧",
            "指定ディスカッションの投稿一覧を取得します。message_id を指定すると返信一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "discussion_id": { "type": "string" },
                    "message_id": { "type": "string" },
                    "include_replies": { "type": "boolean" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id", "discussion_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_calendar_items",
            "カレンダー予定一覧",
            "Blackboard のカレンダー予定一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "item_type": { "type": "string" },
                    "since": { "type": "string" },
                    "until": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_course_members",
            "コース参加者一覧",
            "指定コースの参加者（メンバーシップ）一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "role": { "type": "string" },
                    "availability": { "type": "string" },
                    "expand": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1 },
                    "offset": { "type": "integer", "minimum": 0 },
                    "fields": { "type": "string" }
                },
                "required": ["course_id"]
            })),
            read_annotations(true),
        ),
        // --- 9 write tools (default_policy: ask) ---
        tool_def(
            "create_attempt",
            "課題提出（試行）の作成",
            "指定した評定表カラムに新しい提出・試行を作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "column_id": { "type": "string" },
                    "user_id": { "type": "string" },
                    "status": { "type": "string" },
                    "text": { "type": "string" },
                    "notes": { "type": "string" },
                    "feedback": { "type": "string" },
                    "group_override": { "type": "boolean" },
                    "display_grade": { "type": "object" }
                },
                "required": ["course_id", "column_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "update_attempt",
            "課題提出（試行）の更新",
            "既存の提出・試行を更新します（PATCH）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "column_id": { "type": "string" },
                    "attempt_id": { "type": "string" },
                    "status": { "type": "string" },
                    "text": { "type": "string" },
                    "notes": { "type": "string" },
                    "feedback": { "type": "string" },
                    "score": { "type": "number" },
                    "group_override": { "type": "boolean" }
                },
                "required": ["course_id", "column_id", "attempt_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "upload_file",
            "ファイルのアップロード",
            "Base64 エンコードされたファイルを /learn/api/public/v1/uploads へ multipart/form-data でアップロードします。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "filename": { "type": "string" },
                    "filecontent_base64": { "type": "string" },
                    "content_type": { "type": "string", "default": "application/octet-stream" }
                },
                "required": ["filename", "filecontent_base64"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "attach_attempt_file",
            "提出へのファイル添付",
            "upload_file で取得した upload_id を課題提出・試行に添付します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "attempt_id": { "type": "string" },
                    "upload_id": { "type": "string" },
                    "name": { "type": "string" }
                },
                "required": ["course_id", "attempt_id", "upload_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "post_discussion_message",
            "ディスカッションへの投稿",
            "指定ディスカッションに新しい投稿（スレッド）を作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "discussion_id": { "type": "string" },
                    "body": { "type": "string" },
                    "message_type": { "type": "string" },
                    "is_anonymous": { "type": "boolean" }
                },
                "required": ["course_id", "discussion_id", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "reply_discussion_message",
            "ディスカッション投稿への返信",
            "指定したディスカッション投稿に返信を作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "discussion_id": { "type": "string" },
                    "message_id": { "type": "string" },
                    "body": { "type": "string" },
                    "is_anonymous": { "type": "boolean" }
                },
                "required": ["course_id", "discussion_id", "message_id", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_announcement",
            "お知らせの作成",
            "システム全体または指定コース（course_id 指定時）にお知らせを作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "title": { "type": "string" },
                    "body": { "type": "string" },
                    "draft": { "type": "boolean" },
                    "availability": { "type": "object" }
                },
                "required": ["title", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_calendar_item",
            "カレンダー予定の作成",
            "カレンダーに新しい予定を作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "calendar_id": { "type": "string" },
                    "title": { "type": "string" },
                    "start": { "type": "string" },
                    "end": { "type": "string" },
                    "item_type": { "type": "string" },
                    "description": { "type": "string" },
                    "location": { "type": "string" },
                    "color": { "type": "string" }
                },
                "required": ["calendar_id", "title", "start", "end"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "create_course_content",
            "コースコンテンツの作成",
            "コース直下または指定した親コンテンツ（parent_id 指定時）の子としてコンテンツを作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string" },
                    "parent_id": { "type": "string" },
                    "title": { "type": "string" },
                    "body": { "type": "string" },
                    "description": { "type": "string" },
                    "content_handler": {},
                    "availability": { "type": "object" },
                    "position": { "type": "integer" }
                },
                "required": ["course_id", "title"]
            })),
            write_annotations(false),
        ),
    ]
}

pub fn map_blackboard_error(err: BlackboardError) -> ToolError {
    match err {
        BlackboardError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        BlackboardError::InvalidConfig(msg) | BlackboardError::InvalidInput(msg) => {
            ToolError::InvalidInput(msg.to_string())
        }
        BlackboardError::InvalidSite(msg) => ToolError::InvalidInput(msg),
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

/// Returns sanitized site metadata without tokens, secrets, or URL paths.
pub fn list_sites_result(
    config: &BlackboardMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> BlackboardCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config.configured_sites().map_err(map_blackboard_error)?;
    let default_slot = config
        .resolve_site(None)
        .map_err(map_blackboard_error)?
        .slot;
    let default_id = config
        .default_site_identifier()
        .map_err(map_blackboard_error)?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(map_blackboard_error)?;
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
    config: &BlackboardMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> BlackboardCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(map_blackboard_error)?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn push_opt_str(params: &mut Vec<(String, String)>, key: &str, val: Option<String>) {
    if let Some(s) = val.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        params.push((key.to_string(), s));
    }
}

fn push_opt_u32(params: &mut Vec<(String, String)>, key: &str, val: Option<u32>) {
    if let Some(n) = val {
        params.push((key.to_string(), n.to_string()));
    }
}

fn push_opt_bool(params: &mut Vec<(String, String)>, key: &str, val: Option<bool>) {
    if let Some(b) = val {
        params.push((key.to_string(), if b { "true" } else { "false" }.into()));
    }
}

fn insert_opt_str(map: &mut Map<String, Value>, key: &str, val: Option<String>) {
    if let Some(s) = val {
        map.insert(key.to_string(), Value::String(s));
    }
}

fn insert_opt_bool(map: &mut Map<String, Value>, key: &str, val: Option<bool>) {
    if let Some(b) = val {
        map.insert(key.to_string(), Value::Bool(b));
    }
}

fn insert_opt_value(map: &mut Map<String, Value>, key: &str, val: Option<Value>) {
    if let Some(v) = val {
        map.insert(key.to_string(), v);
    }
}

fn clean_non_empty(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

enum DispatchError {
    Tool(ToolError),
    Blackboard(BlackboardError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<BlackboardError> for DispatchError {
    fn from(err: BlackboardError) -> Self {
        Self::Blackboard(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::Blackboard(err) => map_blackboard_error(err),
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
    config: &BlackboardConfig,
    creds: &BlackboardCredentials,
    token: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    dispatch_tool_raw(name, arguments, config, creds, token, http)
        .map_err(DispatchError::into_tool_error)
}

/// Dispatches a tool using the site's stored access token when present,
/// acquiring or refreshing an OAuth2 token once on HTTP 401 when client
/// credentials are available. Non-401 errors never trigger a retry.
pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &BlackboardConfig,
    creds: &BlackboardCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    let token_creds = TokenCredentials::new(creds.access_token.clone(), creds.has_token_fallback());
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |tok| dispatch_tool_raw(name, arguments, config, creds, tok, http),
        |err| match err {
            DispatchError::Blackboard(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || acquire_oauth_token(config, creds, http).map_err(DispatchError::Blackboard),
    )
    .map_err(DispatchError::into_tool_error)
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &BlackboardConfig,
    creds: &BlackboardCredentials,
    token: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let session = ApiSession {
        config,
        creds,
        token,
        http,
    };
    let value = match name {
        "get_current_user" => {
            #[derive(Deserialize)]
            struct Args {
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", "/learn/api/public/v1/users/me", &query, None)?
        }
        "list_courses" => {
            #[derive(Deserialize)]
            struct Args {
                user_id: Option<String>,
                role: Option<String>,
                availability: Option<String>,
                expand: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let uid = clean_non_empty(args.user_id).unwrap_or_else(|| "me".into());
            let path = format!(
                "/learn/api/public/v1/users/{}/courses",
                encode_path_segment(&uid)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "role", args.role);
            push_opt_str(&mut query, "availability.available", args.availability);
            push_opt_str(&mut query, "expand", args.expand);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "get_course" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                expand: Option<String>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v3/courses/{}",
                encode_path_segment(&args.course_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "expand", args.expand);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_course_contents" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                content_id: Option<String>,
                recursive: Option<bool>,
                reviewable: Option<bool>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = encode_path_segment(&args.course_id)?;
            let path = if let Some(content_id) = clean_non_empty(args.content_id) {
                format!(
                    "/learn/api/public/v1/courses/{cid}/contents/{}/children",
                    encode_path_segment(&content_id)?
                )
            } else {
                format!("/learn/api/public/v1/courses/{cid}/contents")
            };
            let mut query = Vec::new();
            push_opt_bool(&mut query, "recursive", args.recursive);
            push_opt_bool(&mut query, "reviewable", args.reviewable);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "get_content_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                content_id: String,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/contents/{}",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.content_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_content_attachments" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                content_id: String,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/contents/{}/attachments",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.content_id)?
            );
            let mut query = Vec::new();
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_gradebook_columns" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                content_id: Option<String>,
                display_name: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/columns",
                encode_path_segment(&args.course_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "contentId", args.content_id);
            push_opt_str(&mut query, "displayName", args.display_name);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "get_gradebook_column" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                column_id: String,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/columns/{}",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.column_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_attempts" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                column_id: String,
                user_id: Option<String>,
                attempt_statuses: Option<String>,
                created: Option<String>,
                modified: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/columns/{}/attempts",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.column_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "userId", args.user_id);
            push_opt_str(&mut query, "attemptStatuses", args.attempt_statuses);
            push_opt_str(&mut query, "created", args.created);
            push_opt_str(&mut query, "modified", args.modified);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "get_attempt" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                column_id: String,
                attempt_id: String,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/columns/{}/attempts/{}",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.column_id)?,
                encode_path_segment(&args.attempt_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "get_user_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                user_id: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let uid = clean_non_empty(args.user_id).unwrap_or_else(|| "me".into());
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/users/{}",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&uid)?
            );
            let mut query = Vec::new();
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_announcements" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = if let Some(cid) = clean_non_empty(args.course_id) {
                format!(
                    "/learn/api/public/v1/courses/{}/announcements",
                    encode_path_segment(&cid)?
                )
            } else {
                "/learn/api/public/v1/announcements".to_string()
            };
            let mut query = Vec::new();
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_discussions" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/discussions",
                encode_path_segment(&args.course_id)?
            );
            let mut query = Vec::new();
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_discussion_messages" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                discussion_id: String,
                message_id: Option<String>,
                include_replies: Option<bool>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = encode_path_segment(&args.course_id)?;
            let did = encode_path_segment(&args.discussion_id)?;
            let path = if let Some(mid) = clean_non_empty(args.message_id) {
                format!(
                    "/learn/api/public/v1/courses/{cid}/discussions/{did}/messages/{}/replies",
                    encode_path_segment(&mid)?
                )
            } else {
                format!("/learn/api/public/v1/courses/{cid}/discussions/{did}/messages")
            };
            let mut query = Vec::new();
            push_opt_bool(&mut query, "includeReplies", args.include_replies);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "list_calendar_items" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                item_type: Option<String>,
                since: Option<String>,
                until: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_str(&mut query, "courseId", args.course_id);
            push_opt_str(&mut query, "type", args.item_type);
            push_opt_str(&mut query, "since", args.since);
            push_opt_str(&mut query, "until", args.until);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", "/learn/api/public/v1/calendars/items", &query, None)?
        }
        "list_course_members" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                role: Option<String>,
                availability: Option<String>,
                expand: Option<String>,
                limit: Option<u32>,
                offset: Option<u32>,
                fields: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/users",
                encode_path_segment(&args.course_id)?
            );
            let mut query = Vec::new();
            push_opt_str(&mut query, "role", args.role);
            push_opt_str(&mut query, "availability.available", args.availability);
            push_opt_str(&mut query, "expand", args.expand);
            push_opt_u32(&mut query, "limit", args.limit);
            push_opt_u32(&mut query, "offset", args.offset);
            push_opt_str(&mut query, "fields", args.fields);
            session.request("GET", &path, &query, None)?
        }
        "create_attempt" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                column_id: String,
                user_id: Option<String>,
                status: Option<String>,
                text: Option<String>,
                notes: Option<String>,
                feedback: Option<String>,
                group_override: Option<bool>,
                display_grade: Option<Value>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/columns/{}/attempts",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.column_id)?
            );
            let mut body = Map::new();
            insert_opt_str(&mut body, "userId", args.user_id);
            insert_opt_str(&mut body, "status", args.status);
            insert_opt_str(&mut body, "text", args.text);
            insert_opt_str(&mut body, "notes", args.notes);
            insert_opt_str(&mut body, "feedback", args.feedback);
            insert_opt_bool(&mut body, "groupOverride", args.group_override);
            insert_opt_value(&mut body, "displayGrade", args.display_grade);
            session.json("POST", &path, &Value::Object(body))?
        }
        "update_attempt" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                column_id: String,
                attempt_id: String,
                status: Option<String>,
                text: Option<String>,
                notes: Option<String>,
                feedback: Option<String>,
                score: Option<f64>,
                group_override: Option<bool>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v2/courses/{}/gradebook/columns/{}/attempts/{}",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.column_id)?,
                encode_path_segment(&args.attempt_id)?
            );
            let mut body = Map::new();
            insert_opt_str(&mut body, "status", args.status);
            insert_opt_str(&mut body, "text", args.text);
            insert_opt_str(&mut body, "notes", args.notes);
            insert_opt_str(&mut body, "feedback", args.feedback);
            if let Some(score) = args.score {
                body.insert("score".to_string(), json!(score));
            }
            insert_opt_bool(&mut body, "groupOverride", args.group_override);
            session.json("PATCH", &path, &Value::Object(body))?
        }
        "upload_file" => {
            #[derive(Deserialize)]
            struct Args {
                filename: String,
                filecontent_base64: String,
                #[serde(default = "default_content_type")]
                content_type: String,
            }
            fn default_content_type() -> String {
                "application/octet-stream".into()
            }
            let args: Args = parse_args(arguments)?;
            let raw_bytes = base64_decode(&args.filecontent_base64)?;
            let (ct_header, multipart_body) =
                build_multipart_file("file", &args.filename, &args.content_type, &raw_bytes)?;
            session.request(
                "POST",
                "/learn/api/public/v1/uploads",
                &[],
                Some((&ct_header, &multipart_body)),
            )?
        }
        "attach_attempt_file" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                attempt_id: String,
                upload_id: String,
                name: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/gradebook/attempts/{}/files",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.attempt_id)?
            );
            let mut body = Map::new();
            body.insert("uploadId".to_string(), Value::String(args.upload_id));
            insert_opt_str(&mut body, "name", args.name);
            session.json("POST", &path, &Value::Object(body))?
        }
        "post_discussion_message" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                discussion_id: String,
                body: String,
                message_type: Option<String>,
                is_anonymous: Option<bool>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/discussions/{}/messages",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.discussion_id)?
            );
            let mut body = Map::new();
            body.insert("body".to_string(), Value::String(args.body));
            insert_opt_str(&mut body, "type", args.message_type);
            insert_opt_bool(&mut body, "isAnonymous", args.is_anonymous);
            session.json("POST", &path, &Value::Object(body))?
        }
        "reply_discussion_message" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                discussion_id: String,
                message_id: String,
                body: String,
                is_anonymous: Option<bool>,
            }
            let args: Args = parse_args(arguments)?;
            let path = format!(
                "/learn/api/public/v1/courses/{}/discussions/{}/messages/{}/replies",
                encode_path_segment(&args.course_id)?,
                encode_path_segment(&args.discussion_id)?,
                encode_path_segment(&args.message_id)?
            );
            let mut body = Map::new();
            body.insert("body".to_string(), Value::String(args.body));
            insert_opt_bool(&mut body, "isAnonymous", args.is_anonymous);
            session.json("POST", &path, &Value::Object(body))?
        }
        "create_announcement" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: Option<String>,
                title: String,
                body: String,
                draft: Option<bool>,
                availability: Option<Value>,
            }
            let args: Args = parse_args(arguments)?;
            let path = if let Some(cid) = clean_non_empty(args.course_id) {
                format!(
                    "/learn/api/public/v1/courses/{}/announcements",
                    encode_path_segment(&cid)?
                )
            } else {
                "/learn/api/public/v1/announcements".to_string()
            };
            let mut body = Map::new();
            body.insert("title".to_string(), Value::String(args.title));
            body.insert("body".to_string(), Value::String(args.body));
            insert_opt_bool(&mut body, "draft", args.draft);
            insert_opt_value(&mut body, "availability", args.availability);
            session.json("POST", &path, &Value::Object(body))?
        }
        "create_calendar_item" => {
            #[derive(Deserialize)]
            struct Args {
                calendar_id: String,
                title: String,
                start: String,
                end: String,
                item_type: Option<String>,
                description: Option<String>,
                location: Option<String>,
                color: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut body = Map::new();
            body.insert("calendarId".to_string(), Value::String(args.calendar_id));
            body.insert("title".to_string(), Value::String(args.title));
            body.insert("start".to_string(), Value::String(args.start));
            body.insert("end".to_string(), Value::String(args.end));
            insert_opt_str(&mut body, "type", args.item_type);
            insert_opt_str(&mut body, "description", args.description);
            insert_opt_str(&mut body, "location", args.location);
            insert_opt_str(&mut body, "color", args.color);
            session.json(
                "POST",
                "/learn/api/public/v1/calendars/items",
                &Value::Object(body),
            )?
        }
        "create_course_content" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                parent_id: Option<String>,
                title: String,
                body: Option<String>,
                description: Option<String>,
                content_handler: Option<Value>,
                availability: Option<Value>,
                position: Option<i64>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = encode_path_segment(&args.course_id)?;
            let path = if let Some(pid) = clean_non_empty(args.parent_id) {
                format!(
                    "/learn/api/public/v1/courses/{cid}/contents/{}/children",
                    encode_path_segment(&pid)?
                )
            } else {
                format!("/learn/api/public/v1/courses/{cid}/contents")
            };
            let mut body = Map::new();
            body.insert("title".to_string(), Value::String(args.title));
            insert_opt_str(&mut body, "body", args.body);
            insert_opt_str(&mut body, "description", args.description);
            if let Some(handler) = args.content_handler {
                let normalized = match handler {
                    Value::String(id) => json!({ "id": id }),
                    other => other,
                };
                body.insert("contentHandler".to_string(), normalized);
            }
            insert_opt_value(&mut body, "availability", args.availability);
            if let Some(position) = args.position {
                body.insert("position".to_string(), json!(position));
            }
            session.json("POST", &path, &Value::Object(body))?
        }
        other => {
            return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
                "unknown tool: {other}"
            ))));
        }
    };
    Ok(text_result(value.to_string()))
}
