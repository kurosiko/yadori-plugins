use std::collections::BTreeSet;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Anchor {
    pub href: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Table {
    pub class: Option<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormInput {
    pub input_type: String,
    pub name: String,
    pub value: String,
    pub checked: bool,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormTextarea {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormSelect {
    pub name: String,
    pub options: Vec<SelectOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Form {
    pub action: String,
    pub method: String,
    pub enctype: Option<String>,
    pub inputs: Vec<FormInput>,
    pub textareas: Vec<FormTextarea>,
    pub selects: Vec<FormSelect>,
}

impl Form {
    pub fn hidden_fields(&self) -> Vec<(String, String)> {
        self.inputs
            .iter()
            .filter(|i| i.input_type == "hidden" && !i.name.is_empty() && !i.disabled)
            .map(|i| (i.name.clone(), i.value.clone()))
            .collect()
    }

    pub fn submit_buttons(&self) -> Vec<(String, String)> {
        self.inputs
            .iter()
            .filter(|i| {
                matches!(i.input_type.as_str(), "submit" | "image")
                    && !i.name.is_empty()
                    && !i.disabled
            })
            .map(|i| (i.name.clone(), i.value.clone()))
            .collect()
    }

    pub fn is_login_form(&self) -> bool {
        let has_userid = self
            .inputs
            .iter()
            .any(|i| i.name.eq_ignore_ascii_case("userid"));
        let has_password = self.inputs.iter().any(|i| {
            i.name.eq_ignore_ascii_case("password") || i.input_type.eq_ignore_ascii_case("password")
        });
        has_userid && has_password
    }

    pub fn has_file_input(&self) -> bool {
        self.inputs.iter().any(|i| i.input_type == "file")
    }

    pub fn first_file_input_name(&self) -> Option<&str> {
        self.inputs
            .iter()
            .find(|i| i.input_type == "file" && !i.name.is_empty())
            .map(|i| i.name.as_str())
    }

    pub fn first_textarea_name(&self) -> Option<&str> {
        self.textareas
            .iter()
            .find(|t| !t.name.is_empty())
            .map(|t| t.name.as_str())
    }

    pub fn is_confirm_form(&self) -> bool {
        if !self.textareas.is_empty() || self.has_file_input() {
            return false;
        }
        let has_editable_input = self.inputs.iter().any(|i| {
            matches!(
                i.input_type.as_str(),
                "text" | "password" | "email" | "number" | "tel" | "radio" | "checkbox"
            )
        });
        if has_editable_input {
            return false;
        }
        let action_lower = self.action.to_ascii_lowercase();
        if action_lower.contains("confirm") || action_lower.contains("commit") {
            return true;
        }
        self.inputs.iter().any(|i| {
            if i.input_type != "submit" {
                return false;
            }
            let n = i.name.to_ascii_lowercase();
            let v = i.value.to_ascii_lowercase();
            n.contains("confirm")
                || n.contains("commit")
                || n.contains("submit")
                || n.contains("cancel")
                || v.contains("confirm")
                || v.contains("提出")
                || v.contains("確定")
                || v.contains("送信")
                || v.contains("取り消")
                || v.contains("取消")
                || v.contains("はい")
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserInfo {
    pub display_name: Option<String>,
    pub user_id: Option<String>,
    pub affiliation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CourseSummary {
    pub course_id: String,
    pub title: String,
    pub term: Option<String>,
    pub schedule: Option<String>,
    pub instructor: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskSummary {
    pub kind: String,
    pub course_id: Option<String>,
    pub course_title: Option<String>,
    pub item_id: Option<String>,
    pub title: String,
    pub deadline: Option<String>,
    pub status: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewsSummary {
    pub news_id: String,
    pub course_id: String,
    pub title: String,
    pub date: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewsDetail {
    pub news_id: String,
    pub course_id: String,
    pub title: Option<String>,
    pub date: Option<String>,
    pub author: Option<String>,
    pub body: String,
    pub links: Vec<Anchor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContentPageSummary {
    pub page_id: String,
    pub course_id: String,
    pub title: String,
    pub section: Option<String>,
    pub updated_at: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContentPageDetail {
    pub page_id: String,
    pub course_id: String,
    pub title: Option<String>,
    pub body: String,
    pub links: Vec<Anchor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivitySummary {
    pub kind: String,
    pub item_id: String,
    pub course_id: String,
    pub title: String,
    pub status: Option<String>,
    pub start_at: Option<String>,
    pub deadline: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReportDetail {
    pub course_id: String,
    pub report_id: String,
    pub title: Option<String>,
    pub status: Option<String>,
    pub deadline: Option<String>,
    pub description: String,
    pub submitted_text: Option<String>,
    pub attachments: Vec<Anchor>,
    pub forms: Vec<Form>,
    pub can_submit: bool,
    pub can_cancel: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuestionField {
    pub name: String,
    pub field_type: String,
    pub options: Vec<SelectOption>,
    pub current_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivityDetail {
    pub kind: String,
    pub course_id: String,
    pub item_id: String,
    pub title: Option<String>,
    pub status: Option<String>,
    pub deadline: Option<String>,
    pub description: String,
    pub questions: Vec<QuestionField>,
    pub forms: Vec<Form>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThreadSummary {
    pub thread_id: String,
    pub course_id: String,
    pub title: String,
    pub author: Option<String>,
    pub updated_at: Option<String>,
    pub reply_count: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThreadPost {
    pub author: Option<String>,
    pub posted_at: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThreadDetail {
    pub course_id: String,
    pub thread_id: String,
    pub title: Option<String>,
    pub posts: Vec<ThreadPost>,
    pub forms: Vec<Form>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GradeRow {
    pub title: String,
    pub score: Option<String>,
    pub status: Option<String>,
    pub date: Option<String>,
    pub cells: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GradeSummary {
    pub course_id: String,
    pub title: Option<String>,
    pub rows: Vec<GradeRow>,
    pub tables: Vec<Table>,
    pub raw_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CourseOverview {
    pub course_id: String,
    pub title: Option<String>,
    pub news: Vec<NewsSummary>,
    pub reports: Vec<ActivitySummary>,
    pub quizzes: Vec<ActivitySummary>,
    pub surveys: Vec<ActivitySummary>,
    pub contents: Vec<ContentPageSummary>,
    pub threads: Vec<ThreadSummary>,
    pub links: Vec<Anchor>,
}

#[derive(Debug, Clone)]
struct OpenTag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
enum TagEvent {
    Open(OpenTag),
    Close {
        name: String,
        start: usize,
        end: usize,
    },
    Skip {
        start: usize,
        end: usize,
    },
}

pub fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push('&');
            rest = after;
            continue;
        };
        if semi == 0 || semi > 16 {
            out.push('&');
            rest = after;
            continue;
        }
        let ent = &after[..semi];
        if let Some(decoded) = decode_single_entity(ent) {
            out.push_str(decoded);
            rest = &after[semi + 1..];
        } else if let Some(ch) = decode_numeric_entity(ent) {
            out.push(ch);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn decode_single_entity(ent: &str) -> Option<&'static str> {
    match ent {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        "nbsp" => Some(" "),
        _ => None,
    }
}

fn decode_numeric_entity(ent: &str) -> Option<char> {
    let num = ent.strip_prefix('#')?;
    let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        num.parse::<u32>().ok()?
    };
    char::from_u32(code)
}

fn find_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn parse_attrs(raw: &str) -> (Vec<(String, String)>, bool) {
    let bytes = raw.as_bytes();
    let mut i = 0;
    let mut attrs = Vec::new();
    let mut self_closing = false;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'/' {
            self_closing = true;
            i += 1;
            continue;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = raw[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let v_start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let val = decode_entities(&raw[v_start..i]);
                if i < bytes.len() {
                    i += 1;
                }
                val
            } else {
                let v_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                decode_entities(&raw[v_start..i])
            }
        } else {
            String::new()
        };
        attrs.push((name, value));
    }

    (attrs, self_closing)
}

fn find_ascii_ci(haystack: &str, needle_lower: &str, from: usize) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || h.len() < from + n.len() {
        return None;
    }
    let last = h.len() - n.len();
    for i in from..=last {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) {
            return Some(i);
        }
    }
    None
}

fn scan_tags(html: &str) -> Vec<TagEvent> {
    let bytes = html.as_bytes();
    let mut events = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let Some(rel) = bytes[i..].iter().position(|&b| b == b'<') else {
            break;
        };
        let lt = i + rel;
        if lt + 1 >= bytes.len() {
            break;
        }
        if bytes[lt..].starts_with(b"<!--") {
            let end = bytes[lt + 4..]
                .windows(3)
                .position(|w| w == b"-->")
                .map_or(bytes.len(), |end_rel| lt + 4 + end_rel + 3);
            events.push(TagEvent::Skip { start: lt, end });
            i = end;
            continue;
        }
        if bytes[lt + 1] == b'!' || bytes[lt + 1] == b'?' {
            let end = find_tag_end(bytes, lt + 2).map_or(bytes.len(), |gt| gt + 1);
            events.push(TagEvent::Skip { start: lt, end });
            i = end;
            continue;
        }
        if bytes[lt + 1] == b'/' {
            let Some(gt) = find_tag_end(bytes, lt + 2) else {
                break;
            };
            let name = html[lt + 2..gt]
                .trim()
                .split_ascii_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if !name.is_empty() {
                events.push(TagEvent::Close {
                    name,
                    start: lt,
                    end: gt + 1,
                });
            }
            i = gt + 1;
            continue;
        }
        if !bytes[lt + 1].is_ascii_alphabetic() {
            i = lt + 1;
            continue;
        }
        let Some(gt) = find_tag_end(bytes, lt + 1) else {
            break;
        };
        let mut name_end = lt + 1;
        while name_end < gt && !bytes[name_end].is_ascii_whitespace() && bytes[name_end] != b'/' {
            name_end += 1;
        }
        let name = html[lt + 1..name_end].to_ascii_lowercase();
        let (attrs, self_closing) = parse_attrs(&html[name_end..gt]);
        let end = gt + 1;

        if !self_closing && (name == "script" || name == "style") {
            let close_needle = if name == "script" {
                "</script"
            } else {
                "</style"
            };
            let end = find_ascii_ci(html, close_needle, end)
                .and_then(|cs| find_tag_end(bytes, cs + close_needle.len()))
                .map_or(bytes.len(), |close_gt| close_gt + 1);
            events.push(TagEvent::Skip { start: lt, end });
            i = end;
            continue;
        }

        events.push(TagEvent::Open(OpenTag {
            name,
            attrs,
            self_closing,
            start: lt,
            end,
        }));
        i = end;
    }

    events
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn has_attr(attrs: &[(String, String)], key: &str) -> bool {
    attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case(key))
}

fn normalize_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_space = true;
    for ch in input.chars() {
        if ch.is_whitespace() || ch == '\u{00a0}' {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn non_empty(s: String) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn extract_text(html: &str) -> String {
    let events = scan_tags(html);
    let mut out = String::with_capacity(html.len() / 2);
    let mut cursor = 0;

    let is_break_tag = |name: &str| {
        matches!(
            name,
            "br" | "p"
                | "div"
                | "li"
                | "tr"
                | "td"
                | "th"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "dt"
                | "dd"
                | "section"
                | "article"
                | "header"
                | "footer"
        )
    };

    for ev in events {
        match ev {
            TagEvent::Open(tag) => {
                if tag.start > cursor {
                    out.push_str(&html[cursor..tag.start]);
                }
                if is_break_tag(&tag.name) {
                    out.push('\n');
                }
                cursor = tag.end;
            }
            TagEvent::Close { name, start, end } => {
                if start > cursor {
                    out.push_str(&html[cursor..start]);
                }
                if is_break_tag(&name) {
                    out.push('\n');
                }
                cursor = end;
            }
            TagEvent::Skip { start, end } => {
                if start > cursor {
                    out.push_str(&html[cursor..start]);
                }
                cursor = end;
            }
        }
    }
    if cursor < html.len() {
        out.push_str(&html[cursor..]);
    }
    // Re-skip script/style raw text if an unclosed script/style existed.
    let decoded = decode_entities(&out);
    let mut lines = Vec::new();
    for line in decoded.split('\n') {
        let cleaned = normalize_whitespace(line);
        if !cleaned.is_empty() {
            lines.push(cleaned);
        }
    }
    lines.join("\n")
}

fn find_matching_close<'a>(
    events: &'a [TagEvent],
    open_idx: usize,
    tag_name: &str,
) -> Option<(usize, &'a TagEvent)> {
    let mut depth = 1usize;
    for (idx, ev) in events.iter().enumerate().skip(open_idx + 1) {
        match ev {
            TagEvent::Open(tag) if tag.name == tag_name && !tag.self_closing => {
                depth += 1;
            }
            TagEvent::Close { name, .. } if name == tag_name => {
                depth -= 1;
                if depth == 0 {
                    return Some((idx, ev));
                }
            }
            _ => {}
        }
    }
    None
}

fn inner_slice<'a>(
    html: &'a str,
    events: &[TagEvent],
    open_idx: usize,
    open_tag: &OpenTag,
) -> &'a str {
    if open_tag.self_closing {
        return "";
    }
    if let Some((_, TagEvent::Close { start, .. })) =
        find_matching_close(events, open_idx, &open_tag.name)
    {
        &html[open_tag.end..*start]
    } else {
        &html[open_tag.end..]
    }
}

pub fn extract_title(html: &str) -> Option<String> {
    let events = scan_tags(html);
    for target in ["h1", "h2", "title"] {
        for (idx, ev) in events.iter().enumerate() {
            if let TagEvent::Open(tag) = ev
                && tag.name == target
            {
                let text = extract_text(inner_slice(html, &events, idx, tag));
                if let Some(clean) = non_empty(normalize_whitespace(&text)) {
                    return Some(clean);
                }
            }
        }
    }
    None
}

pub fn extract_anchors(html: &str) -> Vec<Anchor> {
    let events = scan_tags(html);
    let mut anchors = Vec::new();
    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "a"
            && let Some(href) = attr(&tag.attrs, "href")
        {
            let inner = inner_slice(html, &events, idx, tag);
            let text = normalize_whitespace(&extract_text(inner));
            anchors.push(Anchor {
                href: href.trim().to_string(),
                text,
            });
        }
    }
    anchors
}

pub fn extract_tables(html: &str) -> Vec<Table> {
    let events = scan_tags(html);
    let mut tables = Vec::new();
    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "table"
        {
            let class = attr(&tag.attrs, "class").and_then(|c| non_empty(c.to_string()));
            let inner = inner_slice(html, &events, idx, tag);
            let rows = extract_table_rows_text(inner);
            tables.push(Table { class, rows });
        }
    }
    tables
}

fn extract_table_rows_html(table_html: &str) -> Vec<Vec<String>> {
    let events = scan_tags(table_html);
    let mut rows = Vec::new();
    let mut table_depth = 0usize;
    let mut idx = 0;

    while idx < events.len() {
        match &events[idx] {
            TagEvent::Open(tag) if tag.name == "table" && !tag.self_closing => {
                table_depth += 1;
            }
            TagEvent::Close { name, .. } if name == "table" => {
                table_depth = table_depth.saturating_sub(1);
            }
            TagEvent::Open(tag) if tag.name == "tr" && table_depth == 0 => {
                let tr_inner = inner_slice(table_html, &events, idx, tag);
                let cells = extract_row_cells_html(tr_inner);
                if !cells.is_empty() {
                    rows.push(cells);
                }
            }
            _ => {}
        }
        idx += 1;
    }
    rows
}

fn extract_table_rows_text(table_html: &str) -> Vec<Vec<String>> {
    extract_table_rows_html(table_html)
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|cell| normalize_whitespace(&extract_text(&cell)))
                .collect()
        })
        .collect()
}

fn extract_row_cells_html(tr_html: &str) -> Vec<String> {
    let events = scan_tags(tr_html);
    let mut cells = Vec::new();
    let mut table_depth = 0usize;
    for (idx, ev) in events.iter().enumerate() {
        match ev {
            TagEvent::Open(tag) if tag.name == "table" && !tag.self_closing => {
                table_depth += 1;
            }
            TagEvent::Close { name, .. } if name == "table" => {
                table_depth = table_depth.saturating_sub(1);
            }
            TagEvent::Open(tag) if table_depth == 0 && (tag.name == "td" || tag.name == "th") => {
                let cell = inner_slice(tr_html, &events, idx, tag);
                cells.push(cell.to_string());
            }
            _ => {}
        }
    }
    cells
}

pub fn extract_forms(html: &str) -> Vec<Form> {
    let events = scan_tags(html);
    let mut forms = Vec::new();
    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "form"
        {
            let action = attr(&tag.attrs, "action").unwrap_or("").trim().to_string();
            let method = attr(&tag.attrs, "method")
                .unwrap_or("GET")
                .trim()
                .to_ascii_uppercase();
            let enctype = attr(&tag.attrs, "enctype").and_then(|s| non_empty(s.to_string()));
            let inner = inner_slice(html, &events, idx, tag);
            let inner_events = scan_tags(inner);

            let mut inputs = Vec::new();
            let mut textareas = Vec::new();
            let mut selects = Vec::new();

            for (i_idx, i_ev) in inner_events.iter().enumerate() {
                let TagEvent::Open(it) = i_ev else {
                    continue;
                };
                match it.name.as_str() {
                    "input" => {
                        let input_type = attr(&it.attrs, "type")
                            .unwrap_or("text")
                            .trim()
                            .to_ascii_lowercase();
                        let name = attr(&it.attrs, "name").unwrap_or("").to_string();
                        let value = attr(&it.attrs, "value").unwrap_or("").to_string();
                        let checked = has_attr(&it.attrs, "checked");
                        let disabled = has_attr(&it.attrs, "disabled");
                        inputs.push(FormInput {
                            input_type,
                            name,
                            value,
                            checked,
                            disabled,
                        });
                    }
                    "textarea" => {
                        let name = attr(&it.attrs, "name").unwrap_or("").to_string();
                        let val_html = inner_slice(inner, &inner_events, i_idx, it);
                        let value = decode_entities(val_html);
                        textareas.push(FormTextarea { name, value });
                    }
                    "select" => {
                        let name = attr(&it.attrs, "name").unwrap_or("").to_string();
                        let sel_html = inner_slice(inner, &inner_events, i_idx, it);
                        let sel_events = scan_tags(sel_html);
                        let mut options = Vec::new();
                        for (o_idx, o_ev) in sel_events.iter().enumerate() {
                            if let TagEvent::Open(ot) = o_ev
                                && ot.name == "option"
                            {
                                let opt_inner = inner_slice(sel_html, &sel_events, o_idx, ot);
                                let label = normalize_whitespace(&extract_text(opt_inner));
                                let value = attr(&ot.attrs, "value")
                                    .map(str::to_string)
                                    .unwrap_or_else(|| label.clone());
                                let selected = has_attr(&ot.attrs, "selected");
                                options.push(SelectOption {
                                    value,
                                    label,
                                    selected,
                                });
                            }
                        }
                        selects.push(FormSelect { name, options });
                    }
                    "button" => {
                        let btype = attr(&it.attrs, "type")
                            .unwrap_or("submit")
                            .trim()
                            .to_ascii_lowercase();
                        if btype == "submit" {
                            let name = attr(&it.attrs, "name").unwrap_or("").to_string();
                            let value = attr(&it.attrs, "value")
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    normalize_whitespace(&extract_text(inner_slice(
                                        inner,
                                        &inner_events,
                                        i_idx,
                                        it,
                                    )))
                                });
                            if !name.is_empty() {
                                inputs.push(FormInput {
                                    input_type: "submit".to_string(),
                                    name,
                                    value,
                                    checked: false,
                                    disabled: has_attr(&it.attrs, "disabled"),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }

            forms.push(Form {
                action,
                method,
                enctype,
                inputs,
                textareas,
                selects,
            });
        }
    }
    forms
}

pub fn is_login_page(html: &str) -> bool {
    extract_forms(html).iter().any(Form::is_login_form)
}

fn extract_id_after(href: &str, marker: &str) -> Option<String> {
    let idx = href.find(marker)?;
    let rest = &href[idx + marker.len()..];
    let id: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if id.is_empty() { None } else { Some(id) }
}

fn extract_course_base_id(href: &str) -> Option<String> {
    let idx = href.find("course_")?;
    let rest = &href[idx + "course_".len()..];
    let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if id.is_empty() {
        return None;
    }
    // Reject sub-pages like course_12345_news_1 or course_12345_report
    let after = &rest[id.len()..];
    if after.starts_with('_') {
        return None;
    }
    Some(id)
}

fn extract_course_sub_item(href: &str, kind: &str) -> Option<(String, String)> {
    let idx = href.find("course_")?;
    let rest = &href[idx + "course_".len()..];
    let cid: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if cid.is_empty() {
        return None;
    }
    let marker = format!("_{kind}_");
    let after_cid = &rest[cid.len()..];
    let rest_item = after_cid.strip_prefix(&marker)?;
    let item_id: String = rest_item
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    if item_id.is_empty() {
        None
    } else {
        Some((cid, item_id))
    }
}

fn looks_like_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() >= 10
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && (bytes[4] == b'-' || bytes[4] == b'/')
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && (bytes[7] == b'-' || bytes[7] == b'/')
        && bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return true;
    }
    s.contains("202") && (s.contains(':') || s.contains('/'))
}

fn find_date_in_cells(cells: &[String]) -> Option<String> {
    cells
        .iter()
        .find(|c| looks_like_date(c))
        .cloned()
        .and_then(non_empty)
}

fn looks_like_status(s: &str) -> bool {
    matches!(
        s.trim(),
        "未提出"
            | "提出済"
            | "提出済み"
            | "受付中"
            | "受付終了"
            | "受付前"
            | "下書き"
            | "公開中"
            | "未解答"
            | "解答済"
            | "未回答"
            | "回答済"
            | "採点済"
            | "再提出"
    ) || s.contains("未提出")
        || s.contains("提出済")
        || s.contains("受付中")
        || s.contains("下書き")
        || s.contains("未解答")
        || s.contains("解答済")
        || s.contains("未回答")
        || s.contains("回答済")
}

pub fn parse_user_info(html: &str) -> UserInfo {
    let events = scan_tags(html);
    let mut display_name = None;
    let mut user_id = None;
    let mut affiliation = None;

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev {
            let id_val = attr(&tag.attrs, "id").unwrap_or("").to_ascii_lowercase();
            let class_val = attr(&tag.attrs, "class").unwrap_or("").to_ascii_lowercase();
            let href_val = attr(&tag.attrs, "href").unwrap_or("").to_ascii_lowercase();
            if display_name.is_none()
                && (id_val == "mylink"
                    || id_val == "username"
                    || class_val.contains("myname")
                    || class_val.contains("header-user")
                    || class_val.contains("login-user")
                    || href_val.contains("myprofile"))
            {
                let text =
                    normalize_whitespace(&extract_text(inner_slice(html, &events, idx, tag)));
                if let Some(clean) = non_empty(text) {
                    display_name = Some(clean);
                }
            }
        }
    }

    for table in extract_tables(html) {
        for row in table.rows {
            if row.len() < 2 {
                continue;
            }
            let key = row[0].trim();
            let val = row[1].trim();
            if val.is_empty() {
                continue;
            }
            if display_name.is_none() && (key.contains("氏名") || key.contains("名前")) {
                display_name = Some(val.to_string());
            } else if user_id.is_none()
                && (key.contains("ユーザーID")
                    || key.contains("ユーザID")
                    || key.contains("学籍番号")
                    || key.eq_ignore_ascii_case("user id"))
            {
                user_id = Some(val.to_string());
            } else if affiliation.is_none() && (key.contains("所属") || key.contains("学部")) {
                affiliation = Some(val.to_string());
            }
        }
    }

    UserInfo {
        display_name,
        user_id,
        affiliation,
    }
}

pub fn parse_courses(html: &str) -> Vec<CourseSummary> {
    let mut courses = Vec::new();
    let mut seen = BTreeSet::new();

    let events = scan_tags(html);
    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "tr"
        {
            let tr_html = inner_slice(html, &events, idx, tag);
            let cell_htmls = extract_row_cells_html(tr_html);
            let cell_texts: Vec<String> = cell_htmls
                .iter()
                .map(|c| normalize_whitespace(&extract_text(c)))
                .collect();
            let anchors = extract_anchors(tr_html);
            if let Some(anchor) = anchors
                .iter()
                .find(|a| extract_course_base_id(&a.href).is_some() && !a.text.is_empty())
                && let Some(course_id) = extract_course_base_id(&anchor.href)
                && seen.insert(course_id.clone())
            {
                let mut term = None;
                let mut schedule = None;
                let mut instructor = None;
                for text in &cell_texts {
                    if text.is_empty() || text == &anchor.text || text.contains(&anchor.text) {
                        continue;
                    }
                    if term.is_none()
                        && (text.contains("202")
                            || text.contains("学期")
                            || text.contains("春")
                            || text.contains("秋")
                            || text.contains("通年"))
                    {
                        term = Some(text.clone());
                    } else if schedule.is_none()
                        && ["月", "火", "水", "木", "金", "土", "日"]
                            .iter()
                            .any(|d| text.contains(d))
                        && text.chars().any(|c| c.is_ascii_digit())
                    {
                        schedule = Some(text.clone());
                    } else if instructor.is_none() {
                        instructor = Some(text.clone());
                    }
                }
                courses.push(CourseSummary {
                    course_id,
                    title: anchor.text.clone(),
                    term,
                    schedule,
                    instructor,
                    url: anchor.href.clone(),
                });
            }
        }
    }

    // Fallback for card/grid course lists.
    for anchor in extract_anchors(html) {
        if let Some(course_id) = extract_course_base_id(&anchor.href)
            && !anchor.text.is_empty()
            && seen.insert(course_id.clone())
        {
            courses.push(CourseSummary {
                course_id,
                title: anchor.text,
                term: None,
                schedule: None,
                instructor: None,
                url: anchor.href,
            });
        }
    }

    courses
}

pub fn parse_unsubmitted_tasks(html: &str, kind_hint: &str) -> Vec<TaskSummary> {
    let mut tasks = Vec::new();
    let mut seen = BTreeSet::new();
    let events = scan_tags(html);

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "table"
        {
            let table_class = attr(&tag.attrs, "class").unwrap_or("").to_ascii_lowercase();
            let table_kind = if table_class.contains("report") {
                "report"
            } else if table_class.contains("query") || table_class.contains("quiz") {
                "quiz"
            } else if table_class.contains("survey") {
                "survey"
            } else {
                kind_hint
            };

            let table_html = inner_slice(html, &events, idx, tag);
            for row_htmls in extract_table_rows_html(table_html) {
                let row_joined = row_htmls.join(" ");
                let anchors = extract_anchors(&row_joined);
                let texts: Vec<String> = row_htmls
                    .iter()
                    .map(|c| normalize_whitespace(&extract_text(c)))
                    .collect();

                let task_anchor = anchors.iter().find(|a| {
                    extract_course_sub_item(&a.href, "report").is_some()
                        || extract_course_sub_item(&a.href, "query").is_some()
                        || extract_course_sub_item(&a.href, "survey").is_some()
                });
                let Some(ta) = task_anchor else {
                    continue;
                };
                if !seen.insert(ta.href.clone()) {
                    continue;
                }

                let (kind, course_id, item_id) =
                    if let Some((cid, iid)) = extract_course_sub_item(&ta.href, "report") {
                        ("report".to_string(), Some(cid), Some(iid))
                    } else if let Some((cid, iid)) = extract_course_sub_item(&ta.href, "query") {
                        ("quiz".to_string(), Some(cid), Some(iid))
                    } else if let Some((cid, iid)) = extract_course_sub_item(&ta.href, "survey") {
                        ("survey".to_string(), Some(cid), Some(iid))
                    } else {
                        (table_kind.to_string(), None, None)
                    };

                let course_title = anchors
                    .iter()
                    .find(|a| extract_course_base_id(&a.href).is_some() && !a.text.is_empty())
                    .map(|a| a.text.clone())
                    .or_else(|| {
                        texts
                            .iter()
                            .find(|t| {
                                !t.is_empty()
                                    && *t != &ta.text
                                    && !looks_like_date(t)
                                    && !looks_like_status(t)
                            })
                            .cloned()
                    });
                let deadline = texts.iter().rev().find(|t| looks_like_date(t)).cloned();
                let status = texts.iter().find(|t| looks_like_status(t)).cloned();

                tasks.push(TaskSummary {
                    kind,
                    course_id,
                    course_title,
                    item_id,
                    title: ta.text.clone(),
                    deadline,
                    status,
                    url: ta.href.clone(),
                });
            }
        }
    }

    // Fallback for link lists outside standard tables.
    for anchor in extract_anchors(html) {
        if seen.contains(&anchor.href) || anchor.text.is_empty() {
            continue;
        }
        let parsed = extract_course_sub_item(&anchor.href, "report")
            .map(|(c, i)| ("report", c, i))
            .or_else(|| extract_course_sub_item(&anchor.href, "query").map(|(c, i)| ("quiz", c, i)))
            .or_else(|| {
                extract_course_sub_item(&anchor.href, "survey").map(|(c, i)| ("survey", c, i))
            });
        if let Some((kind, cid, iid)) = parsed {
            seen.insert(anchor.href.clone());
            tasks.push(TaskSummary {
                kind: kind.to_string(),
                course_id: Some(cid),
                course_title: None,
                item_id: Some(iid),
                title: anchor.text,
                deadline: None,
                status: None,
                url: anchor.href,
            });
        }
    }

    tasks
}

pub fn parse_news_list(html: &str, course_id: &str) -> Vec<NewsSummary> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let events = scan_tags(html);

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "tr"
        {
            let tr_html = inner_slice(html, &events, idx, tag);
            let cell_texts: Vec<String> = extract_row_cells_html(tr_html)
                .iter()
                .map(|c| normalize_whitespace(&extract_text(c)))
                .collect();
            for anchor in extract_anchors(tr_html) {
                if let Some((cid, nid)) = extract_course_sub_item(&anchor.href, "news")
                    && (course_id.is_empty() || cid == course_id)
                    && !anchor.text.is_empty()
                    && seen.insert(nid.clone())
                {
                    items.push(NewsSummary {
                        news_id: nid,
                        course_id: cid,
                        title: anchor.text,
                        date: find_date_in_cells(&cell_texts),
                        url: anchor.href,
                    });
                }
            }
        }
    }

    for anchor in extract_anchors(html) {
        if let Some((cid, nid)) = extract_course_sub_item(&anchor.href, "news")
            && (course_id.is_empty() || cid == course_id)
            && !anchor.text.is_empty()
            && seen.insert(nid.clone())
        {
            items.push(NewsSummary {
                news_id: nid,
                course_id: cid,
                title: anchor.text,
                date: None,
                url: anchor.href,
            });
        }
    }
    items
}

pub fn parse_news_detail(html: &str, course_id: &str, news_id: &str) -> NewsDetail {
    let title = extract_title(html);
    let mut date = None;
    let mut author = None;
    let mut body_parts = Vec::new();

    for table in extract_tables(html) {
        for row in table.rows {
            if row.len() >= 2 {
                let k = row[0].trim();
                let v = row[1].trim();
                if date.is_none()
                    && (k.contains("日時") || k.contains("掲載") || looks_like_date(v))
                {
                    date = non_empty(v.to_string());
                }
                if author.is_none() && (k.contains("投稿者") || k.contains("発信")) {
                    author = non_empty(v.to_string());
                }
            }
        }
    }

    let events = scan_tags(html);
    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "div"
            && let Some(class) = attr(&tag.attrs, "class")
        {
            let lower = class.to_ascii_lowercase();
            if lower.contains("articletext")
                || lower.contains("news-body")
                || lower.contains("contentbody")
                || lower.contains("msg-text")
            {
                let text = extract_text(inner_slice(html, &events, idx, tag));
                if !text.is_empty() {
                    body_parts.push(text);
                }
            }
        }
    }

    let body = if body_parts.is_empty() {
        extract_text(html)
    } else {
        body_parts.join("\n")
    };
    let links = extract_anchors(html)
        .into_iter()
        .filter(|a| {
            !a.href.is_empty() && !a.href.starts_with('#') && !a.href.starts_with("javascript:")
        })
        .collect();

    NewsDetail {
        news_id: news_id.to_string(),
        course_id: course_id.to_string(),
        title,
        date,
        author,
        body,
        links,
    }
}

pub fn parse_content_list(html: &str, course_id: &str) -> Vec<ContentPageSummary> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let events = scan_tags(html);

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "tr"
        {
            let tr_html = inner_slice(html, &events, idx, tag);
            let cell_texts: Vec<String> = extract_row_cells_html(tr_html)
                .iter()
                .map(|c| normalize_whitespace(&extract_text(c)))
                .collect();
            for anchor in extract_anchors(tr_html) {
                if let Some((cid, pid)) = extract_course_sub_item(&anchor.href, "page")
                    && (course_id.is_empty() || cid == course_id)
                    && !anchor.text.is_empty()
                    && seen.insert(pid.clone())
                {
                    let section = cell_texts
                        .iter()
                        .find(|t| !t.is_empty() && *t != &anchor.text && !looks_like_date(t))
                        .cloned();
                    items.push(ContentPageSummary {
                        page_id: pid,
                        course_id: cid,
                        title: anchor.text,
                        section,
                        updated_at: find_date_in_cells(&cell_texts),
                        url: anchor.href,
                    });
                }
            }
        }
    }

    for anchor in extract_anchors(html) {
        if let Some((cid, pid)) = extract_course_sub_item(&anchor.href, "page")
            && (course_id.is_empty() || cid == course_id)
            && !anchor.text.is_empty()
            && seen.insert(pid.clone())
        {
            items.push(ContentPageSummary {
                page_id: pid,
                course_id: cid,
                title: anchor.text,
                section: None,
                updated_at: None,
                url: anchor.href,
            });
        }
    }
    items
}

pub fn parse_content_page(html: &str, course_id: &str, page_id: &str) -> ContentPageDetail {
    let title = extract_title(html);
    let mut body_parts = Vec::new();
    let events = scan_tags(html);
    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "div"
            && let Some(class) = attr(&tag.attrs, "class")
        {
            let lower = class.to_ascii_lowercase();
            if lower.contains("articletext")
                || lower.contains("contentbody")
                || lower.contains("pagetext")
            {
                let text = extract_text(inner_slice(html, &events, idx, tag));
                if !text.is_empty() {
                    body_parts.push(text);
                }
            }
        }
    }
    let body = if body_parts.is_empty() {
        extract_text(html)
    } else {
        body_parts.join("\n")
    };
    let links = extract_anchors(html)
        .into_iter()
        .filter(|a| {
            !a.href.is_empty() && !a.href.starts_with('#') && !a.href.starts_with("javascript:")
        })
        .collect();
    ContentPageDetail {
        page_id: page_id.to_string(),
        course_id: course_id.to_string(),
        title,
        body,
        links,
    }
}

pub fn parse_activity_list(html: &str, course_id: &str, kind: &str) -> Vec<ActivitySummary> {
    let url_kind = match kind {
        "quiz" => "query",
        other => other,
    };
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let events = scan_tags(html);

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "tr"
        {
            let tr_html = inner_slice(html, &events, idx, tag);
            let cell_texts: Vec<String> = extract_row_cells_html(tr_html)
                .iter()
                .map(|c| normalize_whitespace(&extract_text(c)))
                .collect();
            for anchor in extract_anchors(tr_html) {
                if let Some((cid, iid)) = extract_course_sub_item(&anchor.href, url_kind)
                    && (course_id.is_empty() || cid == course_id)
                    && !anchor.text.is_empty()
                    && seen.insert(iid.clone())
                {
                    let dates: Vec<String> = cell_texts
                        .iter()
                        .filter(|t| looks_like_date(t))
                        .cloned()
                        .collect();
                    let (start_at, deadline) = match dates.len() {
                        0 => (None, None),
                        1 => (None, Some(dates[0].clone())),
                        _ => (Some(dates[0].clone()), Some(dates[dates.len() - 1].clone())),
                    };
                    let status = cell_texts.iter().find(|t| looks_like_status(t)).cloned();
                    items.push(ActivitySummary {
                        kind: kind.to_string(),
                        item_id: iid,
                        course_id: cid,
                        title: anchor.text,
                        status,
                        start_at,
                        deadline,
                        url: anchor.href,
                    });
                }
            }
        }
    }

    for anchor in extract_anchors(html) {
        if let Some((cid, iid)) = extract_course_sub_item(&anchor.href, url_kind)
            && (course_id.is_empty() || cid == course_id)
            && !anchor.text.is_empty()
            && seen.insert(iid.clone())
        {
            items.push(ActivitySummary {
                kind: kind.to_string(),
                item_id: iid,
                course_id: cid,
                title: anchor.text,
                status: None,
                start_at: None,
                deadline: None,
                url: anchor.href,
            });
        }
    }
    items
}

pub fn parse_report_detail(html: &str, course_id: &str, report_id: &str) -> ReportDetail {
    let title = extract_title(html);
    let mut status = None;
    let mut deadline = None;
    let mut submitted_text = None;

    for table in extract_tables(html) {
        for row in table.rows {
            if row.len() < 2 {
                continue;
            }
            let k = row[0].trim();
            let v = row[1].trim();
            if v.is_empty() {
                continue;
            }
            if status.is_none() && (k.contains("状態") || k.contains("提出状況")) {
                status = Some(v.to_string());
            } else if deadline.is_none() && (k.contains("締切") || k.contains("受付終了")) {
                deadline = Some(v.to_string());
            } else if submitted_text.is_none() && (k.contains("提出内容") || k.contains("提出本文"))
            {
                submitted_text = Some(v.to_string());
            }
        }
    }

    let forms = extract_forms(html);
    let can_submit = forms.iter().any(|f| {
        !f.is_login_form()
            && (f.has_file_input()
                || !f.textareas.is_empty()
                || f.inputs.iter().any(|i| {
                    i.input_type == "submit"
                        && (i.name.to_ascii_lowercase().contains("submit")
                            || i.value.contains("提出")
                            || i.value.contains("確認"))
                }))
    });
    let can_cancel = forms.iter().any(|f| {
        !f.is_login_form()
            && f.inputs.iter().any(|i| {
                i.input_type == "submit"
                    && (i.name.to_ascii_lowercase().contains("cancel")
                        || i.name.to_ascii_lowercase().contains("withdraw")
                        || i.value.contains("取り消")
                        || i.value.contains("取消"))
            })
    });

    let attachments = extract_anchors(html)
        .into_iter()
        .filter(|a| {
            let h = a.href.to_ascii_lowercase();
            h.contains("download")
                || h.contains("file")
                || h.contains("report_")
                || h.ends_with(".pdf")
                || h.ends_with(".docx")
                || h.ends_with(".zip")
        })
        .collect();

    ReportDetail {
        course_id: course_id.to_string(),
        report_id: report_id.to_string(),
        title,
        status,
        deadline,
        description: extract_text(html),
        submitted_text,
        attachments,
        forms,
        can_submit,
        can_cancel,
    }
}

fn build_question_fields(forms: &[Form]) -> Vec<QuestionField> {
    let mut fields = Vec::new();
    for form in forms {
        if form.is_login_form() {
            continue;
        }
        let mut radio_groups: Vec<(String, Vec<SelectOption>, Option<String>)> = Vec::new();
        for inp in &form.inputs {
            if inp.name.is_empty()
                || matches!(
                    inp.input_type.as_str(),
                    "hidden" | "submit" | "button" | "image" | "reset"
                )
            {
                continue;
            }
            if inp.input_type == "radio" || inp.input_type == "checkbox" {
                let opt = SelectOption {
                    value: inp.value.clone(),
                    label: inp.value.clone(),
                    selected: inp.checked,
                };
                if let Some((_, opts, cur)) =
                    radio_groups.iter_mut().find(|(n, _, _)| n == &inp.name)
                {
                    if inp.checked && cur.is_none() {
                        *cur = Some(inp.value.clone());
                    }
                    opts.push(opt);
                } else {
                    let cur = inp.checked.then(|| inp.value.clone());
                    radio_groups.push((inp.name.clone(), vec![opt], cur));
                }
            } else {
                fields.push(QuestionField {
                    name: inp.name.clone(),
                    field_type: inp.input_type.clone(),
                    options: Vec::new(),
                    current_value: non_empty(inp.value.clone()),
                });
            }
        }
        for (name, options, current_value) in radio_groups {
            fields.push(QuestionField {
                name,
                field_type: "choice".to_string(),
                options,
                current_value,
            });
        }
        for ta in &form.textareas {
            if ta.name.is_empty() {
                continue;
            }
            fields.push(QuestionField {
                name: ta.name.clone(),
                field_type: "textarea".to_string(),
                options: Vec::new(),
                current_value: non_empty(ta.value.clone()),
            });
        }
        for sel in &form.selects {
            if sel.name.is_empty() {
                continue;
            }
            let current_value = sel
                .options
                .iter()
                .find(|o| o.selected)
                .map(|o| o.value.clone());
            fields.push(QuestionField {
                name: sel.name.clone(),
                field_type: "select".to_string(),
                options: sel.options.clone(),
                current_value,
            });
        }
    }
    fields
}

pub fn parse_activity_detail(
    html: &str,
    kind: &str,
    course_id: &str,
    item_id: &str,
) -> ActivityDetail {
    let title = extract_title(html);
    let mut status = None;
    let mut deadline = None;
    for table in extract_tables(html) {
        for row in table.rows {
            if row.len() >= 2 {
                let k = row[0].trim();
                let v = row[1].trim();
                if status.is_none() && (k.contains("状態") || k.contains("状況")) {
                    status = non_empty(v.to_string());
                } else if deadline.is_none() && (k.contains("締切") || k.contains("受付終了"))
                {
                    deadline = non_empty(v.to_string());
                }
            }
        }
    }
    let forms = extract_forms(html);
    let questions = build_question_fields(&forms);
    ActivityDetail {
        kind: kind.to_string(),
        course_id: course_id.to_string(),
        item_id: item_id.to_string(),
        title,
        status,
        deadline,
        description: extract_text(html),
        questions,
        forms,
    }
}

pub fn parse_thread_list(html: &str, course_id: &str) -> Vec<ThreadSummary> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let events = scan_tags(html);

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && tag.name == "tr"
        {
            let tr_html = inner_slice(html, &events, idx, tag);
            let cell_texts: Vec<String> = extract_row_cells_html(tr_html)
                .iter()
                .map(|c| normalize_whitespace(&extract_text(c)))
                .collect();
            for anchor in extract_anchors(tr_html) {
                if let Some((cid, tid)) = extract_course_sub_item(&anchor.href, "topics")
                    && (course_id.is_empty() || cid == course_id)
                    && !anchor.text.is_empty()
                    && seen.insert(tid.clone())
                {
                    let updated_at = find_date_in_cells(&cell_texts);
                    let reply_count = cell_texts
                        .iter()
                        .find(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
                        .cloned();
                    let author = cell_texts
                        .iter()
                        .find(|t| {
                            !t.is_empty()
                                && *t != &anchor.text
                                && !looks_like_date(t)
                                && !t.chars().all(|c| c.is_ascii_digit())
                        })
                        .cloned();
                    items.push(ThreadSummary {
                        thread_id: tid,
                        course_id: cid,
                        title: anchor.text,
                        author,
                        updated_at,
                        reply_count,
                        url: anchor.href,
                    });
                }
            }
        }
    }

    for anchor in extract_anchors(html) {
        if let Some((cid, tid)) = extract_course_sub_item(&anchor.href, "topics")
            && (course_id.is_empty() || cid == course_id)
            && !anchor.text.is_empty()
            && seen.insert(tid.clone())
        {
            items.push(ThreadSummary {
                thread_id: tid,
                course_id: cid,
                title: anchor.text,
                author: None,
                updated_at: None,
                reply_count: None,
                url: anchor.href,
            });
        }
    }
    items
}

pub fn parse_thread_detail(html: &str, course_id: &str, thread_id: &str) -> ThreadDetail {
    let title = extract_title(html);
    let mut posts = Vec::new();
    let events = scan_tags(html);

    for (idx, ev) in events.iter().enumerate() {
        if let TagEvent::Open(tag) = ev
            && matches!(tag.name.as_str(), "div" | "article")
            && let Some(class) = attr(&tag.attrs, "class")
        {
            let lower = class.to_ascii_lowercase();
            if lower.contains("msg-box")
                || lower.contains("thread-post")
                || lower.contains("comment")
                || lower.contains("articletext")
            {
                let inner = inner_slice(html, &events, idx, tag);
                let body = extract_text(inner);
                if !body.is_empty() {
                    let posted_at = body
                        .split('\n')
                        .find(|l| looks_like_date(l))
                        .map(str::to_string);
                    posts.push(ThreadPost {
                        author: None,
                        posted_at,
                        body,
                    });
                }
            }
        }
    }

    if posts.is_empty() {
        for table in extract_tables(html) {
            for row in table.rows {
                if row.len() >= 2 && row.iter().any(|c| looks_like_date(c)) {
                    let posted_at = find_date_in_cells(&row);
                    let author = row.first().and_then(|s| non_empty(s.clone()));
                    let body = row.last().cloned().unwrap_or_default();
                    if !body.is_empty() {
                        posts.push(ThreadPost {
                            author,
                            posted_at,
                            body,
                        });
                    }
                }
            }
        }
    }

    if posts.is_empty() {
        let fallback = extract_text(html);
        if !fallback.is_empty() {
            posts.push(ThreadPost {
                author: None,
                posted_at: None,
                body: fallback,
            });
        }
    }

    ThreadDetail {
        course_id: course_id.to_string(),
        thread_id: thread_id.to_string(),
        title,
        posts,
        forms: extract_forms(html),
    }
}

pub fn parse_grades(html: &str, course_id: &str) -> GradeSummary {
    let title = extract_title(html);
    let tables = extract_tables(html);
    let mut rows = Vec::new();
    for table in &tables {
        for row in &table.rows {
            if row.len() < 2 {
                continue;
            }
            let first = row[0].trim();
            if first.is_empty() || first == "タイトル" || first == "項目" {
                continue;
            }
            let score = row
                .iter()
                .skip(1)
                .find(|c| {
                    let t = c.trim();
                    !t.is_empty()
                        && !looks_like_date(t)
                        && (t.chars().any(|ch| ch.is_ascii_digit())
                            || matches!(
                                t,
                                "S" | "A"
                                    | "B"
                                    | "C"
                                    | "D"
                                    | "F"
                                    | "合"
                                    | "否"
                                    | "秀"
                                    | "優"
                                    | "良"
                                    | "可"
                            ))
                })
                .cloned();
            let status = row.iter().find(|c| looks_like_status(c)).cloned();
            let date = find_date_in_cells(row);
            rows.push(GradeRow {
                title: first.to_string(),
                score,
                status,
                date,
                cells: row.clone(),
            });
        }
    }
    GradeSummary {
        course_id: course_id.to_string(),
        title,
        rows,
        tables,
        raw_text: extract_text(html),
    }
}

pub fn parse_course_overview(html: &str, course_id: &str) -> CourseOverview {
    let title = extract_title(html);
    let news = parse_news_list(html, course_id);
    let reports = parse_activity_list(html, course_id, "report");
    let quizzes = parse_activity_list(html, course_id, "quiz");
    let surveys = parse_activity_list(html, course_id, "survey");
    let contents = parse_content_list(html, course_id);
    let threads = parse_thread_list(html, course_id);
    let needle = format!("course_{course_id}");
    let links = extract_anchors(html)
        .into_iter()
        .filter(|a| a.href.contains(&needle) && !a.text.is_empty())
        .collect();

    CourseOverview {
        course_id: course_id.to_string(),
        title,
        news,
        reports,
        quizzes,
        surveys,
        contents,
        threads,
        links,
    }
}

pub fn find_link_matching(html: &str, needle: &str) -> Option<String> {
    extract_anchors(html)
        .into_iter()
        .find(|a| {
            a.href
                .to_ascii_lowercase()
                .contains(&needle.to_ascii_lowercase())
        })
        .map(|a| a.href)
}

pub fn extract_first_id_for_marker(html: &str, marker: &str) -> Option<String> {
    extract_anchors(html)
        .into_iter()
        .find_map(|a| extract_id_after(&a.href, marker))
}
