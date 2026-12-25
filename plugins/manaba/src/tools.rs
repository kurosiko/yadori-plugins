use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::html::{self, Form};
use crate::manaba::{
    HttpClient, ManabaClient, ManabaConfig, ManabaCredentials, ManabaError, ManabaMultiConfig,
    MultipartFile, SiteSlot, base64_decode, login_with_password, redact_with_values, validate_id,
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
                "description": "対象 manaba サイトの呼び名またはスロット名（list_sites で確認）。省略時は default_site。"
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
    let course_schema = json!({
        "type": "object",
        "properties": { "course_id": { "type": "string", "minLength": 1 } },
        "required": ["course_id"]
    });
    let report_schema = json!({
        "type": "object",
        "properties": {
            "course_id": { "type": "string", "minLength": 1 },
            "report_id": { "type": "string", "minLength": 1 }
        },
        "required": ["course_id", "report_id"]
    });
    let nv_array_schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "value": { "type": "string" }
            },
            "required": ["name", "value"]
        }
    });

    vec![
        // --- 18 read tools ---
        tool_def(
            "list_sites",
            "登録済みサイトの一覧",
            "設定済み manaba サイトのスロット・エイリアス・ホスト・既定マーカー・認証モードを秘密情報や URL パスを含めず返します。",
            empty_obj.clone(),
            read_annotations(false),
        ),
        tool_def(
            "get_user_info",
            "ユーザー情報の確認",
            "manaba ホーム画面からログイン中ユーザーの氏名・ID・所属等を取得します。",
            with_site_prop(empty_obj),
            read_annotations(true),
        ),
        tool_def(
            "list_courses",
            "履修中のコース一覧",
            "履修中のコース一覧（ID・科目名・学期・曜限・担当教員）を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "year": { "type": "string" },
                    "term": { "type": "string" }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_unsubmitted_tasks",
            "未提出課題の一覧",
            "ホーム画面の未提出レポート・小テスト・アンケート一覧を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": ["all", "report", "query", "quiz", "survey"],
                        "default": "all"
                    }
                }
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_course_overview",
            "コース概要の確認",
            "指定コースのニュース・コンテンツ・レポート・小テスト・アンケート・スレッド概要を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "list_news",
            "コースニュース一覧",
            "指定コースのニュース一覧を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "get_news_detail",
            "コースニュースの詳細",
            "指定コースのニュース本文・掲載日時・リンクを取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "news_id": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "news_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_course_contents",
            "コースコンテンツ一覧",
            "指定コースのコンテンツページ一覧を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "get_content_page",
            "コンテンツページの表示",
            "指定コースのコンテンツページ本文・リンクを取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "page_id": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "page_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_reports",
            "レポート一覧",
            "指定コースのレポート一覧・期限・提出状態を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "get_report_detail",
            "レポートの詳細と提出状況",
            "指定レポートの説明・提出状況・添付ファイル・フォーム構造を取得します。",
            with_site_prop(report_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "list_quizzes",
            "小テスト一覧",
            "指定コースの小テスト一覧を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "get_quiz_detail",
            "小テストの詳細と設問",
            "指定小テストの説明・設問・選択肢・フォーム構造を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "quiz_id": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "quiz_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_surveys",
            "アンケート一覧",
            "指定コースのアンケート一覧を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "get_survey_detail",
            "アンケートの詳細と設問",
            "指定アンケートの説明・設問・選択肢・フォーム構造を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "survey_id": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "survey_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "list_threads",
            "スレッド一覧",
            "指定コースの掲示板スレッド一覧を取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        tool_def(
            "get_thread_detail",
            "スレッドの詳細と返信",
            "指定スレッドの投稿・返信一覧および返信フォーム構造を取得します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "thread_id": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "thread_id"]
            })),
            read_annotations(true),
        ),
        tool_def(
            "get_grades",
            "コースの成績確認",
            "指定コースの成績一覧・テーブルを取得します。",
            with_site_prop(course_schema.clone()),
            read_annotations(true),
        ),
        // --- 10 write tools (default_policy: ask) ---
        tool_def(
            "save_report_draft",
            "レポートの下書きを保存",
            "レポート本文を下書きとして保存します（最終提出は行いません）。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "report_id": { "type": "string", "minLength": 1 },
                    "text": { "type": "string" }
                },
                "required": ["course_id", "report_id", "text"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "submit_report",
            "レポートを提出",
            "テキストおよび任意の Base64 添付ファイル（multipart/form-data）でレポートを提出します。hidden フィールドと確認ステップを自動処理します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "report_id": { "type": "string", "minLength": 1 },
                    "text": { "type": "string" },
                    "filename": { "type": "string" },
                    "filecontent_base64": { "type": "string" },
                    "content_type": { "type": "string", "default": "application/octet-stream" },
                    "confirm": { "type": "boolean", "default": true }
                },
                "required": ["course_id", "report_id"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "upload_report_file",
            "レポートの添付ファイルをアップロード",
            "Base64 エンコードされたファイルをレポート提出フォームへアップロードします。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "report_id": { "type": "string", "minLength": 1 },
                    "filename": { "type": "string", "minLength": 1 },
                    "filecontent_base64": { "type": "string" },
                    "content_type": { "type": "string", "default": "application/octet-stream" }
                },
                "required": ["course_id", "report_id", "filename", "filecontent_base64"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "cancel_report_submission",
            "レポート提出を取り消す",
            "提出済みレポートの提出を取り消します。確認画面がある場合は自動確定します。",
            with_site_prop(report_schema),
            write_annotations(true),
        ),
        tool_def(
            "start_quiz",
            "小テストを開始",
            "小テストの受験を開始し、設問と入力フォーム情報を返します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "quiz_id": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "quiz_id"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "submit_quiz",
            "小テストの解答を提出",
            "小テストの解答を送信し、確認画面がある場合は自動確定します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "quiz_id": { "type": "string", "minLength": 1 },
                    "answers": nv_array_schema.clone(),
                    "confirm": { "type": "boolean", "default": true }
                },
                "required": ["course_id", "quiz_id", "answers"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "submit_survey",
            "アンケートの回答を提出",
            "アンケートの回答を送信し、確認画面がある場合は自動確定します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "survey_id": { "type": "string", "minLength": 1 },
                    "answers": nv_array_schema,
                    "confirm": { "type": "boolean", "default": true }
                },
                "required": ["course_id", "survey_id", "answers"]
            })),
            write_annotations(true),
        ),
        tool_def(
            "create_thread",
            "新規スレッドを作成",
            "指定コースの掲示板に新規スレッドを作成します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "title": { "type": "string", "minLength": 1 },
                    "body": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "title", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "reply_thread",
            "スレッドに返信を投稿",
            "指定スレッドに返信メッセージを投稿します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "thread_id": { "type": "string", "minLength": 1 },
                    "body": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "thread_id", "body"]
            })),
            write_annotations(false),
        ),
        tool_def(
            "submit_attendance",
            "出席コードを送信",
            "指定コースの出席確認コードを送信します。",
            with_site_prop(json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "string", "minLength": 1 },
                    "code": { "type": "string", "minLength": 1 }
                },
                "required": ["course_id", "code"]
            })),
            write_annotations(true),
        ),
    ]
}

pub fn map_manaba_error(err: ManabaError, secrets: &[String]) -> ToolError {
    let msg = redact_with_values(&err.to_string(), secrets);
    match err {
        ManabaError::NotConfigured(_) => ToolError::NotConfigured(msg),
        ManabaError::InvalidConfig(_)
        | ManabaError::InvalidSite(_)
        | ManabaError::InvalidInput(_) => ToolError::InvalidInput(msg),
        _ => ToolError::Upstream(msg),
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

/// Returns sanitized site metadata without secrets or URL paths.
pub fn list_sites_result(
    config: &ManabaMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> ManabaCredentials,
) -> Result<CallResult, ToolError> {
    let sites = config
        .configured_sites()
        .map_err(|e| map_manaba_error(e, &[]))?;
    let default_slot = config
        .resolve_site(None)
        .map_err(|e| map_manaba_error(e, &[]))?
        .slot;
    let default_id = config
        .default_site_identifier()
        .map_err(|e| map_manaba_error(e, &[]))?;

    let mut entries = Vec::with_capacity(sites.len());
    for site in sites {
        let host = site.host().map_err(|e| map_manaba_error(e, &[]))?;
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
    config: &ManabaMultiConfig,
    creds_for_slot: impl Fn(SiteSlot) -> ManabaCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    if name == "list_sites" {
        return list_sites_result(config, creds_for_slot);
    }
    let requested_site = extract_site_arg(arguments)?;
    let resolved = config
        .resolve_site(requested_site.as_deref())
        .map_err(|e| map_manaba_error(e, &[]))?;
    let creds = creds_for_slot(resolved.slot);
    dispatch_tool_with_recovery(name, arguments, &resolved.config, &creds, http)
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn is_read_only_tool(name: &str) -> bool {
    list_tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.annotations.read_only)
}

enum DispatchError {
    Tool(ToolError),
    Manaba(ManabaError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<ManabaError> for DispatchError {
    fn from(err: ManabaError) -> Self {
        Self::Manaba(err)
    }
}

impl DispatchError {
    fn into_tool_error(self, secrets: &[String]) -> ToolError {
        match self {
            Self::Tool(err) => match err {
                ToolError::InvalidInput(m) => {
                    ToolError::InvalidInput(redact_with_values(&m, secrets))
                }
                ToolError::NotConfigured(m) => {
                    ToolError::NotConfigured(redact_with_values(&m, secrets))
                }
                ToolError::Upstream(m) => ToolError::Upstream(redact_with_values(&m, secrets)),
                ToolError::Internal(m) => ToolError::Internal(redact_with_values(&m, secrets)),
            },
            Self::Manaba(err) => map_manaba_error(err, secrets),
        }
    }
}

pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &ManabaConfig,
    creds: &ManabaCredentials,
    http: &dyn HttpClient,
) -> Result<CallResult, ToolError> {
    let secrets = creds.secret_values();
    let token_creds = TokenCredentials::new(
        creds.cookie().map(str::to_string),
        creds.has_password_credentials(),
    );
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |cookie| dispatch_tool_raw(name, arguments, config, cookie, secrets.clone(), http),
        |err| match err {
            DispatchError::Manaba(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || login_with_password(config, creds, http).map_err(DispatchError::Manaba),
    )
    .map_err(|e| e.into_tool_error(&secrets))
}

fn upsert_field(fields: &mut Vec<(String, String)>, name: &str, value: String) {
    if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| k == name) {
        *existing = value;
    } else {
        fields.push((name.to_string(), value));
    }
}

fn pick_submit_button(form: &Form, keywords: &[&str]) -> Option<(String, String)> {
    let buttons = form.submit_buttons();
    for kw in keywords {
        let kw_lower = kw.to_ascii_lowercase();
        if let Some(btn) = buttons.iter().find(|(n, v)| {
            n.to_ascii_lowercase().contains(&kw_lower) || v.to_ascii_lowercase().contains(&kw_lower)
        }) {
            return Some(btn.clone());
        }
    }
    buttons.into_iter().next()
}

fn pick_confirm_form(html_str: &str) -> Option<Form> {
    html::extract_forms(html_str)
        .into_iter()
        .find(|f| !f.is_login_form() && f.is_confirm_form())
}

fn sanitize_filename(raw: &str) -> Result<String, ManabaError> {
    let name = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err(ManabaError::InvalidInput(
            "filename must not be empty".into(),
        ));
    }
    Ok(name.to_string())
}

fn maybe_confirm(
    client: &ManabaClient<'_>,
    current_url: &str,
    html_str: &str,
    confirm: bool,
    keywords: &[&str],
) -> Result<(String, String, bool), ManabaError> {
    if !confirm {
        return Ok((current_url.to_string(), html_str.to_string(), false));
    }
    let Some(confirm_form) = pick_confirm_form(html_str) else {
        return Ok((current_url.to_string(), html_str.to_string(), false));
    };
    let mut fields = confirm_form.hidden_fields();
    if let Some((bn, bv)) = pick_submit_button(&confirm_form, keywords) {
        fields.push((bn, bv));
    }
    let (next_url, next_html) =
        client.post_form_html(&confirm_form.action, current_url, &fields, false)?;
    Ok((next_url, next_html, true))
}

fn form_is_multipart(form: &Form) -> bool {
    form.enctype
        .as_deref()
        .is_some_and(|e| e.to_ascii_lowercase().contains("multipart/form-data"))
}

fn build_file_part(
    field_name: &str,
    filename: &str,
    b64: &str,
    content_type: Option<&str>,
) -> Result<MultipartFile, ManabaError> {
    let clean_name = sanitize_filename(filename)?;
    let data = base64_decode(b64)?;
    Ok(MultipartFile {
        field_name: field_name.to_string(),
        filename: clean_name,
        content_type: content_type
            .unwrap_or("application/octet-stream")
            .to_string(),
        data,
    })
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &ManabaConfig,
    cookie_header: &str,
    extra_secrets: Vec<String>,
    http: &dyn HttpClient,
) -> Result<CallResult, DispatchError> {
    let client = ManabaClient::new(config, cookie_header, extra_secrets, http);

    let value = match name {
        "get_user_info" => {
            let (url, page) = client.get_html("home", true)?;
            json!({ "url": url, "user": html::parse_user_info(&page) })
        }
        "list_courses" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default)]
                year: Option<String>,
                #[serde(default)]
                term: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let mut query = Vec::new();
            if let Some(y) = args.year.filter(|s| !s.trim().is_empty()) {
                query.push(("Year".to_string(), y));
            }
            if let Some(t) = args.term.filter(|s| !s.trim().is_empty()) {
                query.push(("Term".to_string(), t));
            }
            let path = if query.is_empty() {
                "home_course".to_string()
            } else {
                format!("home_course?{}", crate::manaba::encode_form(&query))
            };
            let (url, page) = client.get_html(&path, true)?;
            let courses = html::parse_courses(&page);
            json!({ "url": url, "courses": courses })
        }
        "list_unsubmitted_tasks" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default = "default_all")]
                kind: String,
            }
            fn default_all() -> String {
                "all".into()
            }
            let args: Args = parse_args(arguments)?;
            let k = args.kind.trim().to_ascii_lowercase();
            let pages: &[(&str, &str)] = match k.as_str() {
                "all" | "" => &[
                    ("home_summary_report", "report"),
                    ("home_summary_query", "quiz"),
                    ("home_summary_survey", "survey"),
                ],
                "report" => &[("home_summary_report", "report")],
                "query" | "quiz" => &[("home_summary_query", "quiz")],
                "survey" => &[("home_summary_survey", "survey")],
                _ => {
                    return Err(DispatchError::Tool(ToolError::InvalidInput(
                        "kind must be one of: all, report, query, quiz, survey".into(),
                    )));
                }
            };
            let mut tasks = Vec::new();
            for (path, hint) in pages {
                let (_, page) = client.get_html(path, true)?;
                tasks.extend(html::parse_unsubmitted_tasks(&page, hint));
            }
            json!({ "tasks": tasks })
        }
        "get_course_overview" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}"), true)?;
            serde_json::to_value(html::parse_course_overview(&page, &cid))
                .map_err(|_| ManabaError::Decode("failed to serialize overview"))?
        }
        "list_news" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_news"), true)?;
            json!({ "course_id": cid, "news": html::parse_news_list(&page, &cid) })
        }
        "get_news_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                news_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let nid = validate_id(&args.news_id, "news_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_news_{nid}"), true)?;
            serde_json::to_value(html::parse_news_detail(&page, &cid, &nid))
                .map_err(|_| ManabaError::Decode("failed to serialize news detail"))?
        }
        "list_course_contents" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_page"), true)?;
            json!({ "course_id": cid, "contents": html::parse_content_list(&page, &cid) })
        }
        "get_content_page" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                page_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let pid = validate_id(&args.page_id, "page_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_page_{pid}"), true)?;
            serde_json::to_value(html::parse_content_page(&page, &cid, &pid))
                .map_err(|_| ManabaError::Decode("failed to serialize content page"))?
        }
        "list_reports" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_report"), true)?;
            json!({ "course_id": cid, "reports": html::parse_activity_list(&page, &cid, "report") })
        }
        "get_report_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                report_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let rid = validate_id(&args.report_id, "report_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_report_{rid}"), true)?;
            serde_json::to_value(html::parse_report_detail(&page, &cid, &rid))
                .map_err(|_| ManabaError::Decode("failed to serialize report detail"))?
        }
        "list_quizzes" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_query"), true)?;
            json!({ "course_id": cid, "quizzes": html::parse_activity_list(&page, &cid, "quiz") })
        }
        "get_quiz_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                quiz_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let qid = validate_id(&args.quiz_id, "quiz_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_query_{qid}"), true)?;
            serde_json::to_value(html::parse_activity_detail(&page, "quiz", &cid, &qid))
                .map_err(|_| ManabaError::Decode("failed to serialize quiz detail"))?
        }
        "list_surveys" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_survey"), true)?;
            json!({ "course_id": cid, "surveys": html::parse_activity_list(&page, &cid, "survey") })
        }
        "get_survey_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                survey_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let sid = validate_id(&args.survey_id, "survey_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_survey_{sid}"), true)?;
            serde_json::to_value(html::parse_activity_detail(&page, "survey", &cid, &sid))
                .map_err(|_| ManabaError::Decode("failed to serialize survey detail"))?
        }
        "list_threads" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_topics"), true)?;
            json!({ "course_id": cid, "threads": html::parse_thread_list(&page, &cid) })
        }
        "get_thread_detail" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                thread_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let tid = validate_id(&args.thread_id, "thread_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_topics_{tid}"), true)?;
            serde_json::to_value(html::parse_thread_detail(&page, &cid, &tid))
                .map_err(|_| ManabaError::Decode("failed to serialize thread detail"))?
        }
        "get_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (_, page) = client.get_html(&format!("course_{cid}_grade"), true)?;
            serde_json::to_value(html::parse_grades(&page, &cid))
                .map_err(|_| ManabaError::Decode("failed to serialize grades"))?
        }
        // --- Write tools (pre_dispatch = true on initial GET, false on write POST) ---
        "save_report_draft" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                report_id: String,
                text: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let rid = validate_id(&args.report_id, "report_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_report_{rid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| !f.is_login_form() && !f.textareas.is_empty())
                .or_else(|| forms.iter().find(|f| !f.is_login_form()))
                .ok_or(ManabaError::Decode("report draft form not found"))?;
            let mut fields = form.hidden_fields();
            let text_field = form.first_textarea_name().unwrap_or("ReportText");
            upsert_field(&mut fields, text_field, args.text);
            if let Some((bn, bv)) =
                pick_submit_button(form, &["draft", "save", "下書き", "一時保存", "保存"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (final_url, resp_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            json!({
                "ok": true,
                "status": "draft_saved",
                "course_id": cid,
                "report_id": rid,
                "url": final_url,
                "title": html::extract_title(&resp_html),
            })
        }
        "submit_report" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                report_id: String,
                #[serde(default)]
                text: Option<String>,
                #[serde(default)]
                filename: Option<String>,
                #[serde(default)]
                filecontent_base64: Option<String>,
                #[serde(default)]
                content_type: Option<String>,
                #[serde(default = "default_true")]
                confirm: bool,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let rid = validate_id(&args.report_id, "report_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_report_{rid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| !f.is_login_form() && (f.has_file_input() || !f.textareas.is_empty()))
                .or_else(|| forms.iter().find(|f| !f.is_login_form()))
                .ok_or(ManabaError::Decode("report submit form not found"))?;

            let mut fields = form.hidden_fields();
            if let Some(text) = args.text {
                let text_field = form.first_textarea_name().unwrap_or("ReportText");
                upsert_field(&mut fields, text_field, text);
            }
            if let Some((bn, bv)) = pick_submit_button(form, &["submit", "confirm", "提出", "確認"])
            {
                upsert_field(&mut fields, &bn, bv);
            }

            let (post_url, post_html) = if let Some(b64) = args.filecontent_base64 {
                let fname = args.filename.as_deref().ok_or_else(|| {
                    ManabaError::InvalidInput(
                        "filename is required when filecontent_base64 is provided".into(),
                    )
                })?;
                let file_field = form.first_file_input_name().unwrap_or("File");
                let part = build_file_part(file_field, fname, &b64, args.content_type.as_deref())?;
                client.post_multipart_html(&form.action, &page_url, &fields, &[part], false)?
            } else if form_is_multipart(form) {
                client.post_multipart_html(&form.action, &page_url, &fields, &[], false)?
            } else {
                client.post_form_html(&form.action, &page_url, &fields, false)?
            };

            let needs_confirm = pick_confirm_form(&post_html).is_some();
            let (final_url, final_html, confirmed) = maybe_confirm(
                &client,
                &post_url,
                &post_html,
                args.confirm,
                &["confirm", "commit", "submit", "提出", "確定", "送信"],
            )?;
            let status = if needs_confirm && !confirmed {
                "confirmation_required"
            } else {
                "submitted"
            };
            json!({
                "ok": true,
                "status": status,
                "confirmed": confirmed,
                "course_id": cid,
                "report_id": rid,
                "url": final_url,
                "title": html::extract_title(&final_html),
                "message": html::extract_text(&final_html).chars().take(500).collect::<String>(),
            })
        }
        "upload_report_file" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                report_id: String,
                filename: String,
                filecontent_base64: String,
                #[serde(default)]
                content_type: Option<String>,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let rid = validate_id(&args.report_id, "report_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_report_{rid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| !f.is_login_form() && f.has_file_input())
                .or_else(|| forms.iter().find(|f| !f.is_login_form()))
                .ok_or(ManabaError::Decode("report upload form not found"))?;
            let mut fields = form.hidden_fields();
            if let Some((bn, bv)) = pick_submit_button(
                form,
                &["upload", "add", "draft", "添付", "アップロード", "保存"],
            ) {
                upsert_field(&mut fields, &bn, bv);
            }
            let file_field = form.first_file_input_name().unwrap_or("File");
            let part = build_file_part(
                file_field,
                &args.filename,
                &args.filecontent_base64,
                args.content_type.as_deref(),
            )?;
            let byte_len = part.data.len();
            let clean_filename = part.filename.clone();
            let (final_url, resp_html) =
                client.post_multipart_html(&form.action, &page_url, &fields, &[part], false)?;
            json!({
                "ok": true,
                "status": "file_uploaded",
                "course_id": cid,
                "report_id": rid,
                "filename": clean_filename,
                "bytes": byte_len,
                "url": final_url,
                "title": html::extract_title(&resp_html),
            })
        }
        "cancel_report_submission" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                report_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let rid = validate_id(&args.report_id, "report_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_report_{rid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| {
                    !f.is_login_form()
                        && (f.action.to_ascii_lowercase().contains("cancel")
                            || f.inputs.iter().any(|i| {
                                i.input_type == "submit"
                                    && (i.name.to_ascii_lowercase().contains("cancel")
                                        || i.name.to_ascii_lowercase().contains("withdraw")
                                        || i.value.contains("取り消")
                                        || i.value.contains("取消")
                                        || i.value.contains("再提出"))
                            }))
                })
                .ok_or(ManabaError::Decode("report cancel form not found"))?;
            let mut fields = form.hidden_fields();
            if let Some((bn, bv)) = pick_submit_button(
                form,
                &["cancel", "withdraw", "delete", "取り消", "取消", "再提出"],
            ) {
                upsert_field(&mut fields, &bn, bv);
            }
            let (post_url, post_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            let (final_url, final_html, confirmed) = maybe_confirm(
                &client,
                &post_url,
                &post_html,
                true,
                &[
                    "confirm",
                    "cancel",
                    "commit",
                    "取り消",
                    "取消",
                    "確定",
                    "はい",
                ],
            )?;
            json!({
                "ok": true,
                "status": "submission_canceled",
                "confirmed": confirmed,
                "course_id": cid,
                "report_id": rid,
                "url": final_url,
                "title": html::extract_title(&final_html),
            })
        }
        "start_quiz" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                quiz_id: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let qid = validate_id(&args.quiz_id, "quiz_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_query_{qid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| {
                    !f.is_login_form()
                        && f.inputs.iter().any(|i| {
                            i.input_type == "submit"
                                && (i.name.to_ascii_lowercase().contains("start")
                                    || i.value.contains("開始")
                                    || i.value.contains("受験")
                                    || i.value.contains("回答"))
                        })
                })
                .or_else(|| forms.iter().find(|f| !f.is_login_form()))
                .ok_or(ManabaError::Decode("quiz start form not found"))?;
            let mut fields = form.hidden_fields();
            if let Some((bn, bv)) = pick_submit_button(form, &["start", "開始", "受験", "回答"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (final_url, resp_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            json!({
                "ok": true,
                "status": "started",
                "url": final_url,
                "quiz": html::parse_activity_detail(&resp_html, "quiz", &cid, &qid),
            })
        }
        "submit_quiz" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                quiz_id: String,
                answers: Vec<NameValueArg>,
                #[serde(default = "default_true")]
                confirm: bool,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let qid = validate_id(&args.quiz_id, "quiz_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_query_{qid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| !f.is_login_form())
                .ok_or(ManabaError::Decode("quiz submit form not found"))?;
            let mut fields = form.hidden_fields();
            for ans in args.answers {
                upsert_field(&mut fields, &ans.name, ans.value);
            }
            if let Some((bn, bv)) =
                pick_submit_button(form, &["submit", "confirm", "提出", "確認", "解答", "送信"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (post_url, post_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            let needs_confirm = pick_confirm_form(&post_html).is_some();
            let (final_url, final_html, confirmed) = maybe_confirm(
                &client,
                &post_url,
                &post_html,
                args.confirm,
                &["confirm", "commit", "submit", "提出", "確定", "送信"],
            )?;
            let status = if needs_confirm && !confirmed {
                "confirmation_required"
            } else {
                "submitted"
            };
            json!({
                "ok": true,
                "status": status,
                "confirmed": confirmed,
                "course_id": cid,
                "quiz_id": qid,
                "url": final_url,
                "message": html::extract_text(&final_html).chars().take(500).collect::<String>(),
            })
        }
        "submit_survey" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                survey_id: String,
                answers: Vec<NameValueArg>,
                #[serde(default = "default_true")]
                confirm: bool,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let sid = validate_id(&args.survey_id, "survey_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_survey_{sid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| !f.is_login_form())
                .ok_or(ManabaError::Decode("survey submit form not found"))?;
            let mut fields = form.hidden_fields();
            for ans in args.answers {
                upsert_field(&mut fields, &ans.name, ans.value);
            }
            if let Some((bn, bv)) =
                pick_submit_button(form, &["submit", "confirm", "提出", "確認", "回答", "送信"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (post_url, post_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            let needs_confirm = pick_confirm_form(&post_html).is_some();
            let (final_url, final_html, confirmed) = maybe_confirm(
                &client,
                &post_url,
                &post_html,
                args.confirm,
                &["confirm", "commit", "submit", "提出", "確定", "送信"],
            )?;
            let status = if needs_confirm && !confirmed {
                "confirmation_required"
            } else {
                "submitted"
            };
            json!({
                "ok": true,
                "status": status,
                "confirmed": confirmed,
                "course_id": cid,
                "survey_id": sid,
                "url": final_url,
                "message": html::extract_text(&final_html).chars().take(500).collect::<String>(),
            })
        }
        "create_thread" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                title: String,
                body: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (mut page_url, mut page) =
                client.get_html(&format!("course_{cid}_topics"), true)?;
            let mut forms = html::extract_forms(&page);
            let has_create_form = forms
                .iter()
                .any(|f| !f.is_login_form() && !f.textareas.is_empty());
            if !has_create_form
                && let Some(new_link) = html::find_link_matching(&page, "topics_new")
                    .or_else(|| html::find_link_matching(&page, "topics_add"))
            {
                let (u, p) = client.get_url_html(&new_link, &page_url, true)?;
                page_url = u;
                page = p;
                forms = html::extract_forms(&page);
            }
            let form = forms
                .iter()
                .find(|f| !f.is_login_form() && !f.textareas.is_empty())
                .or_else(|| forms.iter().find(|f| !f.is_login_form()))
                .ok_or(ManabaError::Decode("thread creation form not found"))?;
            let mut fields = form.hidden_fields();
            let title_field = form
                .inputs
                .iter()
                .find(|i| {
                    matches!(i.input_type.as_str(), "text" | "")
                        && (i.name.to_ascii_lowercase().contains("title")
                            || i.name.to_ascii_lowercase().contains("subject"))
                })
                .map(|i| i.name.as_str())
                .unwrap_or("Title");
            let body_field = form.first_textarea_name().unwrap_or("Body");
            upsert_field(&mut fields, title_field, args.title.clone());
            upsert_field(&mut fields, body_field, args.body);
            if let Some((bn, bv)) =
                pick_submit_button(form, &["create", "submit", "post", "作成", "投稿", "送信"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (post_url, post_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            let (final_url, final_html, confirmed) = maybe_confirm(
                &client,
                &post_url,
                &post_html,
                true,
                &[
                    "confirm", "commit", "submit", "作成", "投稿", "確定", "送信",
                ],
            )?;
            json!({
                "ok": true,
                "status": "thread_created",
                "confirmed": confirmed,
                "course_id": cid,
                "title": args.title,
                "url": final_url,
                "page_title": html::extract_title(&final_html),
            })
        }
        "reply_thread" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                thread_id: String,
                body: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let tid = validate_id(&args.thread_id, "thread_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_topics_{tid}"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| !f.is_login_form() && !f.textareas.is_empty())
                .or_else(|| forms.iter().find(|f| !f.is_login_form()))
                .ok_or(ManabaError::Decode("thread reply form not found"))?;
            let mut fields = form.hidden_fields();
            let body_field = form.first_textarea_name().unwrap_or("Body");
            upsert_field(&mut fields, body_field, args.body);
            if let Some((bn, bv)) =
                pick_submit_button(form, &["reply", "post", "submit", "返信", "投稿", "送信"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (post_url, post_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            let (final_url, final_html, confirmed) = maybe_confirm(
                &client,
                &post_url,
                &post_html,
                true,
                &[
                    "confirm", "commit", "reply", "submit", "返信", "投稿", "確定", "送信",
                ],
            )?;
            json!({
                "ok": true,
                "status": "replied",
                "confirmed": confirmed,
                "course_id": cid,
                "thread_id": tid,
                "url": final_url,
                "page_title": html::extract_title(&final_html),
            })
        }
        "submit_attendance" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: String,
                code: String,
            }
            let args: Args = parse_args(arguments)?;
            let cid = validate_id(&args.course_id, "course_id")?;
            let (page_url, page) = client.get_html(&format!("course_{cid}_attend"), true)?;
            let forms = html::extract_forms(&page);
            let form = forms
                .iter()
                .find(|f| {
                    !f.is_login_form()
                        && (f.action.to_ascii_lowercase().contains("attend")
                            || f.inputs.iter().any(|i| {
                                matches!(i.input_type.as_str(), "text" | "number" | "tel" | "")
                                    && !i.name.is_empty()
                            }))
                })
                .ok_or(ManabaError::Decode("attendance form not found"))?;
            let mut fields = form.hidden_fields();
            let code_field = form
                .inputs
                .iter()
                .find(|i| {
                    matches!(i.input_type.as_str(), "text" | "number" | "tel" | "")
                        && !i.name.is_empty()
                })
                .map(|i| i.name.as_str())
                .unwrap_or("Code");
            upsert_field(&mut fields, code_field, args.code);
            if let Some((bn, bv)) =
                pick_submit_button(form, &["submit", "attend", "send", "出席", "登録", "送信"])
            {
                upsert_field(&mut fields, &bn, bv);
            }
            let (final_url, resp_html) =
                client.post_form_html(&form.action, &page_url, &fields, false)?;
            json!({
                "ok": true,
                "status": "attendance_submitted",
                "course_id": cid,
                "url": final_url,
                "message": html::extract_text(&resp_html).chars().take(500).collect::<String>(),
            })
        }
        other => {
            return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
                "unknown tool: {other}"
            ))));
        }
    };

    Ok(text_result(value.to_string()))
}
