use serde::Deserialize;
use serde_json::{Map, Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::teams_edu::{
    HttpClient, SiteSlot, TeamsEduConfig, TeamsEduCredentials, TeamsEduError, TeamsEduMultiConfig,
    encode_path_segment, graph_request, refresh_access_token,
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
                "description": "対象アカウントの呼び名またはスロット（primary / site_1 / site_2 / site_3 / site_4）。省略時は default_site。"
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
            "登録済みアカウントの一覧",
            "登録済みの Teams for Education アカウント一覧（スロット・呼び名・ホスト・既定フラグ・認証方式）を秘密情報や URL パスを含めずに返します。",
            empty_obj,
            read_annotations(false),
        ),
        tool_def(
            "get_me",
            "ログイン中ユーザーの教育情報",
            "ログイン中ユーザーの educationUser 情報を取得します（GET /v1.0/education/me）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "select": { "type": "string", "description": "OData $select フィールド（カンマ区切り）。" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_classes",
            "参加中のクラス一覧",
            "ログイン中ユーザーが参加している教育クラス一覧を取得します（GET /v1.0/education/me/classes）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "orderby": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_class",
            "クラス詳細の確認",
            "指定したクラス ID の詳細情報を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "select": { "type": "string" }
                },
                "required": ["class_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_class_members",
            "クラスのメンバー一覧",
            "指定したクラスのメンバー（生徒・教師）一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                },
                "required": ["class_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_class_teachers",
            "クラスの教師一覧",
            "指定したクラスの教師一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                },
                "required": ["class_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_my_assignments",
            "自分の課題一覧",
            "ログイン中ユーザーに割り当てられた全クラスの課題一覧を取得します（GET /v1.0/education/me/assignments）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "orderby": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_class_assignments",
            "クラスの課題一覧",
            "指定したクラスの課題一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "orderby": { "type": "string" },
                    "expand": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                },
                "required": ["class_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_assignment",
            "課題詳細の確認",
            "指定した課題の詳細情報を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "select": { "type": "string" },
                    "expand": { "type": "string" }
                },
                "required": ["class_id", "assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_assignment_resources",
            "課題の添付リソース一覧",
            "指定した課題に添付された教材リソース一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_assignment_rubric",
            "課題のルーブリック取得",
            "指定した課題に関連付けられたルーブリックを取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_submissions",
            "提出物の一覧",
            "指定した課題に対する提出物一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "expand": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                },
                "required": ["class_id", "assignment_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_submission",
            "提出物の詳細",
            "指定した提出物の詳細情報を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" },
                    "select": { "type": "string" },
                    "expand": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_submission_outcomes",
            "提出物の評価・フィードバック一覧",
            "指定した提出物の評価・点数・フィードバック（outcomes）一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_modules",
            "クラスのモジュール一覧",
            "指定したクラスのクラスワーク（モジュール）一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "filter": { "type": "string" },
                    "select": { "type": "string" },
                    "top": { "type": "integer", "minimum": 1, "maximum": 999 }
                },
                "required": ["class_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_module_resources",
            "モジュールのリソース一覧",
            "指定したモジュール内の教材リソース一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "module_id": { "type": "string" }
                },
                "required": ["class_id", "module_id"]
            })),
            read_annotations(true),
        ),
        // --- 10 write tools (default_policy: ask) ---
        tool_def(
            "setup_submission_folder",
            "提出用リソースフォルダーを準備",
            "提出物の SharePoint リソースフォルダーを初期化します（setUpResourcesFolder）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "add_submission_resource",
            "提出物にリソースを追加",
            "提出物に educationSubmissionResource を追加します（resource オブジェクトに @odata.type が必要）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" },
                    "resource": {
                        "type": "object",
                        "description": "例: {\"@odata.type\": \"#microsoft.graph.educationLinkResource\", \"displayName\": \"資料\", \"link\": \"https://example.edu\"}"
                    }
                },
                "required": ["class_id", "assignment_id", "submission_id", "resource"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "delete_submission_resource",
            "提出物のリソースを削除",
            "提出物に添付されたリソースを削除します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" },
                    "resource_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id", "resource_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "submit_assignment",
            "課題を提出",
            "提出物の状態を working から submitted へ遷移させ、課題を提出します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "unsubmit_assignment",
            "課題の提出を取り消し",
            "提出済みの課題を取り消して working 状態へ戻します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "create_assignment",
            "課題を下書き作成",
            "指定したクラスに下書き状態の課題を作成します（公開には publish_assignment を使用）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "display_name": { "type": "string" },
                    "instructions": { "type": "string" },
                    "instructions_content_type": { "type": "string", "enum": ["text", "html"], "default": "text" },
                    "due_date_time": { "type": "string" },
                    "close_date_time": { "type": "string" },
                    "assign_date_time": { "type": "string" },
                    "allow_students_to_add_resources_to_submission": { "type": "boolean" },
                    "max_points": { "type": "number", "minimum": 0 },
                    "assign_to": { "type": "object" }
                },
                "required": ["class_id", "display_name"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "publish_assignment",
            "課題を公開",
            "下書き状態の課題を公開し、生徒に通知・提出物を作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "update_submission_outcome",
            "提出物の評価・フィードバックを更新",
            "提出物の outcome を更新します。outcome オブジェクト、points、または feedback のいずれか 1 つを指定します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" },
                    "outcome_id": { "type": "string" },
                    "outcome": { "type": "object" },
                    "points": { "type": "number", "minimum": 0 },
                    "feedback": { "type": "string" },
                    "feedback_content_type": { "type": "string", "enum": ["text", "html"], "default": "text" }
                },
                "required": ["class_id", "assignment_id", "submission_id", "outcome_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "return_submission",
            "提出物を返却",
            "採点・フィードバック済みの提出物を生徒へ返却します（教師権限が必要）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "reassign_submission",
            "提出物を再割り当て",
            "修正を求めるため提出物を再割り当て状態にして生徒へ戻します（教師権限が必要）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "class_id": { "type": "string" },
                    "assignment_id": { "type": "string" },
                    "submission_id": { "type": "string" }
                },
                "required": ["class_id", "assignment_id", "submission_id"]
            })),
            write_annotations(true),
        ),
    ]
}

pub fn map_error(err: TeamsEduError) -> ToolError {
    match err {
        TeamsEduError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        TeamsEduError::InvalidConfig(msg) => ToolError::InvalidInput(msg.to_string()),
        TeamsEduError::InvalidSite(msg) => ToolError::InvalidInput(msg),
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
    config: &TeamsEduMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> TeamsEduCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config.configured_sites().map_err(map_error)?;
    let default_slot = config.resolve_site(None).map_err(map_error)?.slot;
    let default_id = config.default_site_identifier().map_err(map_error)?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(map_error)?;
        let auth_host = site.auth_host().map_err(map_error)?;
        let tenant_id = site.config.normalized_tenant_id().map_err(map_error)?;
        let creds = creds_for_slot(site.slot);
        entries.push(json!({
            "slot": site.slot.slot_name(),
            "alias": site.alias,
            "host": host,
            "auth_host": auth_host,
            "tenant_id": tenant_id,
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
    config: &TeamsEduMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> TeamsEduCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(map_error)?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn require_non_empty(value: &str, field: &str) -> Result<String, ToolError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ToolError::InvalidInput(format!(
            "argument '{field}' must not be empty"
        )));
    }
    Ok(encode_path_segment(trimmed))
}

fn require_text(value: &str, field: &str) -> Result<String, ToolError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ToolError::InvalidInput(format!(
            "argument '{field}' must not be empty"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_content_type(ct: &str, field: &str) -> Result<&'static str, ToolError> {
    match ct.trim() {
        "text" => Ok("text"),
        "html" => Ok("html"),
        _ => Err(ToolError::InvalidInput(format!(
            "argument '{field}' must be 'text' or 'html'"
        ))),
    }
}

fn push_opt_query(query: &mut Vec<(String, String)>, key: &str, value: Option<String>) {
    if let Some(v) = value.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        query.push((key.to_string(), v.to_string()));
    }
}

fn push_top_query(query: &mut Vec<(String, String)>, top: Option<u32>) -> Result<(), ToolError> {
    if let Some(n) = top {
        if !(1..=999).contains(&n) {
            return Err(ToolError::InvalidInput(
                "argument 'top' must be between 1 and 999".into(),
            ));
        }
        query.push(("$top".to_string(), n.to_string()));
    }
    Ok(())
}

fn default_text_content_type() -> String {
    "text".to_string()
}

enum DispatchError {
    Tool(ToolError),
    TeamsEdu(TeamsEduError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<TeamsEduError> for DispatchError {
    fn from(err: TeamsEduError) -> Self {
        Self::TeamsEdu(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::TeamsEdu(err) => map_error(err),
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
    config: &TeamsEduConfig,
    creds: &TeamsEduCredentials,
    token: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    dispatch_tool_raw(name, arguments, config, creds, token, http)
        .map_err(DispatchError::into_tool_error)
}

/// Dispatches a tool using the account's access token when configured, or refreshes
/// via Microsoft Entra ID OAuth2 immediately when only refresh_token + client_id exist.
/// On HTTP 401 (`PreDispatchTokenRejected`), refreshes once and retries. Non-401 errors
/// never trigger retries.
pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &TeamsEduConfig,
    creds: &TeamsEduCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    let token_creds =
        TokenCredentials::new(creds.access_token.clone(), creds.has_refresh_credentials());
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |tok| dispatch_tool_raw(name, arguments, config, creds, tok, http),
        |err| match err {
            DispatchError::TeamsEdu(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || refresh_access_token(config, creds, http).map_err(DispatchError::TeamsEdu),
    )
    .map_err(DispatchError::into_tool_error)
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &TeamsEduConfig,
    creds: &TeamsEduCredentials,
    token: &str,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let empty_body = json!({});
    let value = match name {
        "get_me" => {
            #[derive(Deserialize)]
            struct Args {
                select: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$select", args.select);
            graph_request(
                config,
                creds,
                token,
                "GET",
                "/education/me",
                &query,
                None,
                &[],
                http,
            )?
        }
        "list_classes" => {
            #[derive(Deserialize)]
            struct Args {
                filter: Option<String>,
                select: Option<String>,
                orderby: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_opt_query(&mut query, "$orderby", args.orderby);
            push_top_query(&mut query, args.top)?;
            graph_request(
                config,
                creds,
                token,
                "GET",
                "/education/me/classes",
                &query,
                None,
                &[],
                http,
            )?
        }
        "get_class" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                select: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$select", args.select);
            let path = format!("/education/classes/{class_id}");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "list_class_members" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                filter: Option<String>,
                select: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_top_query(&mut query, args.top)?;
            let path = format!("/education/classes/{class_id}/members");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "list_class_teachers" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                filter: Option<String>,
                select: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_top_query(&mut query, args.top)?;
            let path = format!("/education/classes/{class_id}/teachers");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "list_my_assignments" => {
            #[derive(Deserialize)]
            struct Args {
                filter: Option<String>,
                select: Option<String>,
                orderby: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_opt_query(&mut query, "$orderby", args.orderby);
            push_top_query(&mut query, args.top)?;
            graph_request(
                config,
                creds,
                token,
                "GET",
                "/education/me/assignments",
                &query,
                None,
                &[],
                http,
            )?
        }
        "list_class_assignments" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                filter: Option<String>,
                select: Option<String>,
                orderby: Option<String>,
                expand: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_opt_query(&mut query, "$orderby", args.orderby);
            push_opt_query(&mut query, "$expand", args.expand);
            push_top_query(&mut query, args.top)?;
            let path = format!("/education/classes/{class_id}/assignments");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "get_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                select: Option<String>,
                expand: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$select", args.select);
            push_opt_query(&mut query, "$expand", args.expand);
            let path = format!("/education/classes/{class_id}/assignments/{assignment_id}");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "list_assignment_resources" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let path =
                format!("/education/classes/{class_id}/assignments/{assignment_id}/resources");
            graph_request(config, creds, token, "GET", &path, &[], None, &[], http)?
        }
        "get_assignment_rubric" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let path = format!("/education/classes/{class_id}/assignments/{assignment_id}/rubric");
            graph_request(config, creds, token, "GET", &path, &[], None, &[], http)?
        }
        "list_submissions" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                filter: Option<String>,
                select: Option<String>,
                expand: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_opt_query(&mut query, "$expand", args.expand);
            push_top_query(&mut query, args.top)?;
            let path =
                format!("/education/classes/{class_id}/assignments/{assignment_id}/submissions");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "get_submission" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
                select: Option<String>,
                expand: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$select", args.select);
            push_opt_query(&mut query, "$expand", args.expand);
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}"
            );
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "list_submission_outcomes" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/outcomes"
            );
            graph_request(config, creds, token, "GET", &path, &[], None, &[], http)?
        }
        "list_modules" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                filter: Option<String>,
                select: Option<String>,
                top: Option<u32>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let mut query = Vec::new();
            push_opt_query(&mut query, "$filter", args.filter);
            push_opt_query(&mut query, "$select", args.select);
            push_top_query(&mut query, args.top)?;
            let path = format!("/education/classes/{class_id}/modules");
            graph_request(config, creds, token, "GET", &path, &query, None, &[], http)?
        }
        "list_module_resources" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                module_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let module_id = require_non_empty(&args.module_id, "module_id")?;
            let path = format!("/education/classes/{class_id}/modules/{module_id}/resources");
            graph_request(config, creds, token, "GET", &path, &[], None, &[], http)?
        }
        "setup_submission_folder" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/setUpResourcesFolder"
            );
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&empty_body),
                &[],
                http,
            )?
        }
        "add_submission_resource" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
                resource: Value,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let has_odata_type = args
                .resource
                .as_object()
                .and_then(|o| o.get("@odata.type"))
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !has_odata_type {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "argument 'resource' must be an object containing a non-empty '@odata.type'"
                        .into(),
                )));
            }
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/resources"
            );
            let body = json!({ "resource": args.resource });
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&body),
                &[],
                http,
            )?
        }
        "delete_submission_resource" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
                resource_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let resource_id = require_non_empty(&args.resource_id, "resource_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/resources/{resource_id}"
            );
            graph_request(config, creds, token, "DELETE", &path, &[], None, &[], http)?
        }
        "submit_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/submit"
            );
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&empty_body),
                &[],
                http,
            )?
        }
        "unsubmit_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/unsubmit"
            );
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&empty_body),
                &[],
                http,
            )?
        }
        "create_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                display_name: String,
                instructions: Option<String>,
                #[serde(default = "default_text_content_type")]
                instructions_content_type: String,
                due_date_time: Option<String>,
                close_date_time: Option<String>,
                assign_date_time: Option<String>,
                allow_students_to_add_resources_to_submission: Option<bool>,
                max_points: Option<f64>,
                assign_to: Option<Value>,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let display_name = require_text(&args.display_name, "display_name")?;
            let mut body = Map::new();
            body.insert("displayName".to_string(), Value::String(display_name));

            if let Some(instructions) = args.instructions {
                let ct = validate_content_type(
                    &args.instructions_content_type,
                    "instructions_content_type",
                )?;
                body.insert(
                    "instructions".to_string(),
                    json!({
                        "contentType": ct,
                        "content": instructions,
                    }),
                );
            }
            if let Some(due) = args
                .due_date_time
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                body.insert("dueDateTime".to_string(), Value::String(due.to_string()));
            }
            if let Some(close) = args
                .close_date_time
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                body.insert(
                    "closeDateTime".to_string(),
                    Value::String(close.to_string()),
                );
            }
            if let Some(assign) = args
                .assign_date_time
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                body.insert(
                    "assignDateTime".to_string(),
                    Value::String(assign.to_string()),
                );
            }
            if let Some(allow) = args.allow_students_to_add_resources_to_submission {
                body.insert(
                    "allowStudentsToAddResourcesToSubmission".to_string(),
                    Value::Bool(allow),
                );
            }
            if let Some(max_points) = args.max_points {
                if !max_points.is_finite() || max_points < 0.0 {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'max_points' must be a non-negative finite number".into(),
                    )));
                }
                body.insert(
                    "grading".to_string(),
                    json!({
                        "@odata.type": "#microsoft.graph.educationAssignmentPointsGradeType",
                        "maxPoints": max_points,
                    }),
                );
            }
            if let Some(assign_to) = args.assign_to {
                if !assign_to.is_object() {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'assign_to' must be a JSON object".into(),
                    )));
                }
                body.insert("assignTo".to_string(), assign_to);
            }

            let path = format!("/education/classes/{class_id}/assignments");
            let payload = Value::Object(body);
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&payload),
                &[],
                http,
            )?
        }
        "publish_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let path = format!("/education/classes/{class_id}/assignments/{assignment_id}/publish");
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&empty_body),
                &[],
                http,
            )?
        }
        "update_submission_outcome" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
                outcome_id: String,
                outcome: Option<Value>,
                points: Option<f64>,
                feedback: Option<String>,
                #[serde(default = "default_text_content_type")]
                feedback_content_type: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let outcome_id = require_non_empty(&args.outcome_id, "outcome_id")?;

            let specified = usize::from(args.outcome.is_some())
                + usize::from(args.points.is_some())
                + usize::from(args.feedback.is_some());
            if specified != 1 {
                return Err(DispatchError::Tool(ToolError::InvalidInput(
                    "specify exactly one of 'outcome', 'points', or 'feedback'".into(),
                )));
            }

            let body = if let Some(outcome) = args.outcome {
                let has_odata_type = outcome
                    .as_object()
                    .and_then(|o| o.get("@odata.type"))
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_odata_type {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'outcome' must be an object containing a non-empty '@odata.type'"
                            .into(),
                    )));
                }
                outcome
            } else if let Some(points) = args.points {
                if !points.is_finite() || points < 0.0 {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "argument 'points' must be a non-negative finite number".into(),
                    )));
                }
                json!({
                    "@odata.type": "#microsoft.graph.educationPointsOutcome",
                    "points": {
                        "@odata.type": "#microsoft.graph.educationAssignmentPointsGrade",
                        "points": points,
                    }
                })
            } else {
                let ct =
                    validate_content_type(&args.feedback_content_type, "feedback_content_type")?;
                let text = args.feedback.unwrap_or_default();
                json!({
                    "@odata.type": "#microsoft.graph.educationFeedbackOutcome",
                    "feedback": {
                        "text": {
                            "contentType": ct,
                            "content": text,
                        }
                    }
                })
            };

            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/outcomes/{outcome_id}"
            );
            graph_request(
                config,
                creds,
                token,
                "PATCH",
                &path,
                &[],
                Some(&body),
                &[],
                http,
            )?
        }
        "return_submission" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/return"
            );
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&empty_body),
                &[],
                http,
            )?
        }
        "reassign_submission" => {
            #[derive(Deserialize)]
            struct Args {
                class_id: String,
                assignment_id: String,
                submission_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let class_id = require_non_empty(&args.class_id, "class_id")?;
            let assignment_id = require_non_empty(&args.assignment_id, "assignment_id")?;
            let submission_id = require_non_empty(&args.submission_id, "submission_id")?;
            let path = format!(
                "/education/classes/{class_id}/assignments/{assignment_id}/submissions/{submission_id}/reassign"
            );
            graph_request(
                config,
                creds,
                token,
                "POST",
                &path,
                &[],
                Some(&empty_body),
                &[("prefer", "include-unknown-enum-members")],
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
