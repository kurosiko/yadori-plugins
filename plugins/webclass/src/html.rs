use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub is_end: bool,
    pub self_closing: bool,
    pub attrs: Vec<(String, String)>,
    pub start: usize,
    pub end: usize,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HtmlLink {
    pub href: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TableCell {
    pub text: String,
    pub links: Vec<HtmlLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HtmlTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<TableCell>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormField {
    pub kind: String,
    pub input_type: String,
    pub name: String,
    pub value: String,
    pub checked: bool,
    pub disabled: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SelectOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HtmlForm {
    pub action: String,
    pub method: String,
    pub enctype: String,
    pub fields: Vec<FormField>,
}

impl HtmlForm {
    pub fn hidden_fields(&self) -> Vec<(String, String)> {
        self.fields
            .iter()
            .filter(|f| {
                !f.disabled && !f.name.is_empty() && f.input_type.eq_ignore_ascii_case("hidden")
            })
            .map(|f| (f.name.clone(), f.value.clone()))
            .collect()
    }

    pub fn find_acs_token(&self) -> Option<String> {
        for f in &self.fields {
            if f.name.eq_ignore_ascii_case("acs_") && !f.value.trim().is_empty() {
                return Some(f.value.trim().to_string());
            }
        }
        extract_acs_token_from_url(&self.action)
    }

    pub fn find_field_name(&self, candidates: &[&str]) -> Option<String> {
        for cand in candidates {
            if let Some(f) = self
                .fields
                .iter()
                .find(|f| !f.name.is_empty() && f.name.eq_ignore_ascii_case(cand))
            {
                return Some(f.name.clone());
            }
        }
        None
    }

    pub fn find_textarea_name(&self) -> Option<String> {
        self.fields
            .iter()
            .find(|f| f.kind == "textarea" && !f.name.is_empty())
            .map(|f| f.name.clone())
    }

    pub fn find_file_input_name(&self) -> Option<String> {
        self.fields
            .iter()
            .find(|f| f.input_type.eq_ignore_ascii_case("file") && !f.name.is_empty())
            .map(|f| f.name.clone())
    }

    pub fn find_password_input_name(&self) -> Option<String> {
        self.fields
            .iter()
            .find(|f| f.input_type.eq_ignore_ascii_case("password") && !f.name.is_empty())
            .map(|f| f.name.clone())
    }

    pub fn find_submit_matching(&self, keywords: &[&str]) -> Option<(String, String)> {
        for f in &self.fields {
            if !matches!(f.input_type.as_str(), "submit" | "button") || f.name.is_empty() {
                continue;
            }
            let name_l = f.name.to_ascii_lowercase();
            let val_l = f.value.to_ascii_lowercase();
            if keywords.iter().any(|kw| {
                let k = kw.to_ascii_lowercase();
                name_l.contains(&k) || val_l.contains(&k) || f.value.contains(kw)
            }) {
                return Some((f.name.clone(), f.value.clone()));
            }
        }
        None
    }

    pub fn first_named_submit(&self) -> Option<(String, String)> {
        self.fields
            .iter()
            .find(|f| f.input_type == "submit" && !f.name.is_empty())
            .map(|f| (f.name.clone(), f.value.clone()))
    }
}

pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&i| i <= 12) {
            let entity = &after[..semi];
            if let Some(ch) = decode_single_entity(entity) {
                out.push_str(&ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(dec) = entity.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    let decoded = match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" | "#39" => "'",
        "nbsp" => " ",
        "copy" => "©",
        "ndash" => "–",
        "mdash" => "—",
        "laquo" => "«",
        "raquo" => "»",
        "hellip" => "…",
        "yen" => "¥",
        "middot" => "·",
        "bull" => "•",
        "rarr" => "→",
        "larr" => "←",
        _ => return None,
    };
    Some(decoded.to_string())
}

pub fn parse_tags(html: &str) -> Vec<Tag> {
    let bytes = html.as_bytes();
    let mut tags = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            break;
        };
        let lt = i + rel_lt;
        if html[lt..].starts_with("<!--") {
            if let Some(rel_end) = html[lt + 4..].find("-->") {
                i = lt + 4 + rel_end + 3;
            } else {
                break;
            }
            continue;
        }
        if html[lt..].starts_with("<!") || html[lt..].starts_with("<?") {
            if let Some(rel_gt) = html[lt + 2..].find('>') {
                i = lt + 2 + rel_gt + 1;
            } else {
                break;
            }
            continue;
        }
        let Some((tag, end_pos)) = parse_single_tag(html, lt) else {
            i = lt + 1;
            continue;
        };
        let tag_name = tag.name.clone();
        let is_end = tag.is_end;
        let self_closing = tag.self_closing;
        tags.push(tag);
        i = end_pos;

        if !is_end
            && !self_closing
            && matches!(tag_name.as_str(), "script" | "style" | "noscript")
            && let Some(close_start) = find_raw_end_tag(html, i, &tag_name)
        {
            i = close_start;
        }
    }
    tags
}

fn find_raw_end_tag(html: &str, start: usize, tag_name: &str) -> Option<usize> {
    let mut pos = start;
    while let Some(rel_lt) = html[pos..].find("</") {
        let lt = pos + rel_lt;
        let after = &html[lt + 2..];
        if after.len() >= tag_name.len() && after[..tag_name.len()].eq_ignore_ascii_case(tag_name) {
            let next_byte = after.as_bytes().get(tag_name.len()).copied();
            if matches!(
                next_byte,
                None | Some(b'>')
                    | Some(b' ')
                    | Some(b'\t')
                    | Some(b'\n')
                    | Some(b'\r')
                    | Some(b'/')
            ) {
                return Some(lt);
            }
        }
        pos = lt + 2;
    }
    None
}

fn parse_single_tag(html: &str, start: usize) -> Option<(Tag, usize)> {
    let bytes = html.as_bytes();
    let mut pos = start + 1;
    if pos >= bytes.len() {
        return None;
    }
    let is_end = if bytes[pos] == b'/' {
        pos += 1;
        true
    } else {
        false
    };
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let name_start = pos;
    while pos < bytes.len()
        && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'-' || bytes[pos] == b':')
    {
        pos += 1;
    }
    if pos == name_start {
        return None;
    }
    let name = html[name_start..pos].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut self_closing = false;

    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        if bytes[pos] == b'>' {
            pos += 1;
            break;
        }
        if bytes[pos] == b'/' {
            pos += 1;
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos < bytes.len() && bytes[pos] == b'>' {
                self_closing = true;
                pos += 1;
                break;
            }
            continue;
        }
        let attr_start = pos;
        while pos < bytes.len()
            && !bytes[pos].is_ascii_whitespace()
            && bytes[pos] != b'='
            && bytes[pos] != b'>'
            && bytes[pos] != b'/'
        {
            pos += 1;
        }
        if pos == attr_start {
            pos += html[pos..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let attr_name = html[attr_start..pos].to_ascii_lowercase();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let value = if pos < bytes.len() && bytes[pos] == b'=' {
            pos += 1;
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos >= bytes.len() {
                String::new()
            } else if bytes[pos] == b'"' || bytes[pos] == b'\'' {
                let quote = bytes[pos];
                pos += 1;
                let val_start = pos;
                while pos < bytes.len() && bytes[pos] != quote {
                    pos += 1;
                }
                let raw = &html[val_start..pos];
                if pos < bytes.len() {
                    pos += 1;
                }
                decode_entities(raw)
            } else {
                let val_start = pos;
                while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() && bytes[pos] != b'>' {
                    pos += 1;
                }
                decode_entities(&html[val_start..pos])
            }
        } else {
            String::new()
        };
        attrs.push((attr_name, value));
    }

    Some((
        Tag {
            name,
            is_end,
            self_closing,
            attrs,
            start,
            end: pos,
        },
        pos,
    ))
}

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "br" | "p"
            | "div"
            | "tr"
            | "li"
            | "ul"
            | "ol"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "table"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "nav"
            | "hr"
            | "dd"
            | "dt"
            | "pre"
            | "blockquote"
            | "option"
    )
}

pub fn extract_text(html: &str) -> String {
    let tags = parse_tags(html);
    let mut buf = String::new();
    let mut cursor = 0usize;
    let mut skip_depth: usize = 0;

    for tag in &tags {
        if skip_depth == 0 && tag.start > cursor {
            buf.push_str(&html[cursor..tag.start]);
        }
        match tag.name.as_str() {
            "script" | "style" | "noscript" => {
                if !tag.is_end && !tag.self_closing {
                    skip_depth += 1;
                } else if tag.is_end {
                    skip_depth = skip_depth.saturating_sub(1);
                }
            }
            name if skip_depth == 0 => {
                if name == "td" || name == "th" {
                    buf.push(' ');
                } else if is_block_tag(name) {
                    buf.push('\n');
                }
            }
            _ => {}
        }
        cursor = tag.end;
    }
    if skip_depth == 0 && cursor < html.len() {
        buf.push_str(&html[cursor..]);
    }
    let decoded = decode_entities(&buf);
    normalize_multiline_text(&decoded)
}

pub fn normalize_inline_text(input: &str) -> String {
    let mut out = String::new();
    for word in input.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn normalize_multiline_text(input: &str) -> String {
    let mut lines = Vec::new();
    for line in input.lines() {
        let cleaned = normalize_inline_text(line);
        if !cleaned.is_empty() {
            lines.push(cleaned);
        }
    }
    lines.join("\n")
}

pub fn extract_title(html: &str) -> Option<String> {
    let tags = parse_tags(html);
    for (idx, tag) in tags.iter().enumerate() {
        if !tag.is_end && tag.name == "title" {
            for close in &tags[idx + 1..] {
                if close.is_end && close.name == "title" {
                    let t = normalize_inline_text(&decode_entities(&html[tag.end..close.start]));
                    if !t.is_empty() {
                        return Some(t);
                    }
                    break;
                }
            }
        }
    }
    for (idx, tag) in tags.iter().enumerate() {
        if !tag.is_end && matches!(tag.name.as_str(), "h1" | "h2") {
            for close in &tags[idx + 1..] {
                if close.is_end && close.name == tag.name {
                    let t = normalize_inline_text(&extract_text(&html[tag.end..close.start]));
                    if !t.is_empty() {
                        return Some(t);
                    }
                    break;
                }
            }
        }
    }
    None
}

pub fn extract_links(html: &str) -> Vec<HtmlLink> {
    let tags = parse_tags(html);
    let mut links = Vec::new();
    let mut active: Option<(String, usize)> = None;

    for tag in tags {
        if tag.name == "a" && !tag.is_end {
            if let Some(href) = tag.attr("href") {
                active = Some((href.trim().to_string(), tag.end));
            }
        } else if tag.name == "a"
            && tag.is_end
            && let Some((href, start)) = active.take()
            && !href.is_empty()
        {
            let inner = extract_text(&html[start..tag.start]);
            links.push(HtmlLink {
                href,
                text: normalize_inline_text(&inner),
            });
        }
    }
    links
}

pub fn extract_frames(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tag in parse_tags(html) {
        if !tag.is_end
            && matches!(tag.name.as_str(), "frame" | "iframe")
            && let Some(src) = tag.attr("src")
        {
            let trimmed = src.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

pub fn extract_tables(html: &str) -> Vec<HtmlTable> {
    let tags = parse_tags(html);
    let mut tables = Vec::new();
    let mut depth = 0usize;
    let mut table_start: Option<usize> = None;

    for tag in tags {
        if tag.name == "table" && !tag.is_end {
            if depth == 0 {
                table_start = Some(tag.end);
            }
            depth += 1;
        } else if tag.name == "table" && tag.is_end && depth > 0 {
            depth -= 1;
            if depth == 0
                && let Some(start) = table_start.take()
            {
                let parsed = parse_table_inner(&html[start..tag.start]);
                if !parsed.headers.is_empty() || !parsed.rows.is_empty() {
                    tables.push(parsed);
                }
            }
        }
    }
    tables
}

fn parse_table_inner(inner: &str) -> HtmlTable {
    let tags = parse_tags(inner);
    let mut headers = Vec::new();
    let mut rows = Vec::new();
    let mut in_tr = false;
    let mut cur_row: Vec<TableCell> = Vec::new();
    let mut cur_is_header_row = true;
    let mut cell_open: Option<(bool, usize)> = None;
    let mut nested_table = 0usize;

    for tag in tags {
        if tag.name == "table" && !tag.is_end {
            nested_table += 1;
            continue;
        }
        if tag.name == "table" && tag.is_end {
            nested_table = nested_table.saturating_sub(1);
            continue;
        }
        if nested_table > 0 {
            continue;
        }
        match (tag.name.as_str(), tag.is_end) {
            ("tr", false) => {
                in_tr = true;
                cur_row.clear();
                cur_is_header_row = true;
            }
            ("tr", true) if in_tr => {
                if !cur_row.is_empty() {
                    if cur_is_header_row && headers.is_empty() {
                        headers = cur_row.iter().map(|c| c.text.clone()).collect();
                    } else {
                        rows.push(std::mem::take(&mut cur_row));
                    }
                }
                in_tr = false;
                cell_open = None;
            }
            ("th", false) if in_tr => {
                cell_open = Some((true, tag.end));
            }
            ("td", false) if in_tr => {
                cur_is_header_row = false;
                cell_open = Some((false, tag.end));
            }
            ("th" | "td", true) if in_tr => {
                if let Some((_is_th, start)) = cell_open.take() {
                    let slice = &inner[start..tag.start];
                    cur_row.push(TableCell {
                        text: normalize_inline_text(&extract_text(slice)),
                        links: extract_links(slice),
                    });
                }
            }
            _ => {}
        }
    }
    HtmlTable { headers, rows }
}

pub fn extract_forms(html: &str) -> Vec<HtmlForm> {
    let tags = parse_tags(html);
    let mut forms = Vec::new();
    let mut cur_form: Option<HtmlForm> = None;
    let mut textarea_open: Option<(String, bool, usize)> = None;
    let mut select_open: Option<(String, bool, Vec<SelectOption>)> = None;
    let mut option_open: Option<(Option<String>, bool, usize)> = None;
    let mut button_open: Option<(String, String, String, bool, usize)> = None;

    for tag in tags {
        match (tag.name.as_str(), tag.is_end) {
            ("form", false) => {
                cur_form = Some(HtmlForm {
                    action: tag.attr("action").unwrap_or("").trim().to_string(),
                    method: tag
                        .attr("method")
                        .unwrap_or("GET")
                        .trim()
                        .to_ascii_uppercase(),
                    enctype: tag
                        .attr("enctype")
                        .unwrap_or("application/x-www-form-urlencoded")
                        .trim()
                        .to_string(),
                    fields: Vec::new(),
                });
            }
            ("form", true) => {
                if let Some(form) = cur_form.take() {
                    forms.push(form);
                }
                textarea_open = None;
                select_open = None;
                option_open = None;
                button_open = None;
            }
            ("input", false) => {
                if let Some(form) = cur_form.as_mut() {
                    let input_type = tag
                        .attr("type")
                        .unwrap_or("text")
                        .trim()
                        .to_ascii_lowercase();
                    form.fields.push(FormField {
                        kind: "input".into(),
                        input_type,
                        name: tag.attr("name").unwrap_or("").to_string(),
                        value: tag.attr("value").unwrap_or("").to_string(),
                        checked: tag.has_attr("checked"),
                        disabled: tag.has_attr("disabled"),
                        options: Vec::new(),
                    });
                }
            }
            ("textarea", false) => {
                if cur_form.is_some() {
                    textarea_open = Some((
                        tag.attr("name").unwrap_or("").to_string(),
                        tag.has_attr("disabled"),
                        tag.end,
                    ));
                }
            }
            ("textarea", true) => {
                if let (Some(form), Some((name, disabled, start))) =
                    (cur_form.as_mut(), textarea_open.take())
                {
                    let value = decode_entities(&html[start..tag.start]);
                    form.fields.push(FormField {
                        kind: "textarea".into(),
                        input_type: "textarea".into(),
                        name,
                        value,
                        checked: false,
                        disabled,
                        options: Vec::new(),
                    });
                }
            }
            ("select", false) => {
                if cur_form.is_some() {
                    select_open = Some((
                        tag.attr("name").unwrap_or("").to_string(),
                        tag.has_attr("disabled"),
                        Vec::new(),
                    ));
                }
            }
            ("option", false) => {
                if select_open.is_some() {
                    option_open = Some((
                        tag.attr("value").map(str::to_string),
                        tag.has_attr("selected"),
                        tag.end,
                    ));
                }
            }
            ("option", true) => {
                if let (Some((_, _, opts)), Some((val_attr, selected, start))) =
                    (select_open.as_mut(), option_open.take())
                {
                    let label = normalize_inline_text(&decode_entities(&html[start..tag.start]));
                    let value = val_attr.unwrap_or_else(|| label.clone());
                    opts.push(SelectOption {
                        value,
                        label,
                        selected,
                    });
                }
            }
            ("select", true) => {
                if let (Some(form), Some((name, disabled, options))) =
                    (cur_form.as_mut(), select_open.take())
                {
                    let selected_val = options
                        .iter()
                        .find(|o| o.selected)
                        .or_else(|| options.first())
                        .map(|o| o.value.clone())
                        .unwrap_or_default();
                    form.fields.push(FormField {
                        kind: "select".into(),
                        input_type: "select".into(),
                        name,
                        value: selected_val,
                        checked: false,
                        disabled,
                        options,
                    });
                }
            }
            ("button", false) => {
                if cur_form.is_some() {
                    button_open = Some((
                        tag.attr("type")
                            .unwrap_or("submit")
                            .trim()
                            .to_ascii_lowercase(),
                        tag.attr("name").unwrap_or("").to_string(),
                        tag.attr("value").unwrap_or("").to_string(),
                        tag.has_attr("disabled"),
                        tag.end,
                    ));
                }
            }
            ("button", true) => {
                if let (Some(form), Some((btn_type, name, val_attr, disabled, start))) =
                    (cur_form.as_mut(), button_open.take())
                {
                    let label = normalize_inline_text(&extract_text(&html[start..tag.start]));
                    let value = if val_attr.is_empty() { label } else { val_attr };
                    form.fields.push(FormField {
                        kind: "button".into(),
                        input_type: btn_type,
                        name,
                        value,
                        checked: false,
                        disabled,
                        options: Vec::new(),
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(form) = cur_form {
        forms.push(form);
    }
    forms
}

pub fn extract_acs_token_from_url(url_or_location: &str) -> Option<String> {
    let mut rest = url_or_location;
    while let Some(idx) = rest.find("acs_=") {
        // Ensure `acs_` is at a query/separator boundary.
        let ok_prefix = idx == 0
            || matches!(
                rest.as_bytes()[idx - 1],
                b'?' | b'&' | b';' | b'"' | b'\'' | b' ' | b'('
            );
        let val_start = idx + 5;
        let tail = &rest[val_start..];
        if ok_prefix {
            let end = tail
                .find(['&', '#', '"', '\'', ' ', '\t', '\r', '\n', '>', ')'])
                .unwrap_or(tail.len());
            let tok = tail[..end].trim();
            if !tok.is_empty() {
                return Some(tok.to_string());
            }
        }
        rest = tail;
    }
    None
}

pub fn extract_acs_token(html: &str) -> Option<String> {
    for form in extract_forms(html) {
        if let Some(tok) = form.find_acs_token() {
            return Some(tok);
        }
    }
    extract_acs_token_from_url(html)
}

pub fn looks_like_login_html(html: &str) -> bool {
    let forms = extract_forms(html);
    let has_password_field = forms.iter().any(|f| f.find_password_input_name().is_some());
    let lower = html.to_ascii_lowercase();
    if has_password_field
        && (lower.contains("login")
            || lower.contains("username")
            || lower.contains("webclass")
            || lower.contains("shibboleth")
            || lower.contains("saml")
            || html.contains("ログイン"))
    {
        return true;
    }
    html.contains("セッションがタイムアウト")
        || html.contains("再ログイン")
        || html.contains("ログインしなおしてください")
        || lower.contains("session has expired")
        || lower.contains("please log in again")
}

// --- Specialized WebClass HTML Parsers ---

#[derive(Debug, Clone, Serialize)]
pub struct UserInfo {
    pub display_name: Option<String>,
    pub user_id: Option<String>,
    pub acs_token_present: bool,
    pub source: &'static str,
}

pub fn parse_user_info(html: &str, acs_present: bool) -> UserInfo {
    let text = extract_text(html);
    let mut display_name = None;
    let mut user_id = None;

    for line in text.lines() {
        let l = line.trim();
        if display_name.is_none()
            && let Some(after) = l.strip_prefix("ようこそ")
        {
            let cleaned = after
                .trim_start_matches([':', '：', ' ', '　'])
                .replace("さん", "")
                .trim()
                .to_string();
            if !cleaned.is_empty() {
                display_name = Some(cleaned);
            }
        }
        if display_name.is_none()
            && (l.contains("ログイン中") || l.contains("ユーザー名"))
            && let Some((_, val)) = l.split_once([':', '：'])
        {
            let v = val.trim();
            if !v.is_empty() {
                display_name = Some(v.to_string());
            }
        }
        if user_id.is_none()
            && (l.contains("学籍番号") || l.contains("ユーザーID") || l.contains("ユーザID"))
            && let Some((_, val)) = l.split_once([':', '：'])
        {
            let v = val.split_whitespace().next().unwrap_or("").trim();
            if !v.is_empty() {
                user_id = Some(v.to_string());
            }
        }
    }

    if display_name.is_none() {
        // Check header user links or spans containing `class="user"` / `id="UserName"`.
        let tags = parse_tags(html);
        for (idx, tag) in tags.iter().enumerate() {
            if !tag.is_end {
                let id_match = tag
                    .attr("id")
                    .is_some_and(|v| v.to_ascii_lowercase().contains("user"));
                let cls_match = tag
                    .attr("class")
                    .is_some_and(|v| v.to_ascii_lowercase().contains("user-name"));
                if (id_match || cls_match)
                    && let Some(close) = tags[idx + 1..]
                        .iter()
                        .find(|t| t.is_end && t.name == tag.name)
                {
                    let val = normalize_inline_text(&extract_text(&html[tag.end..close.start]));
                    if !val.is_empty() && val.len() <= 80 {
                        display_name = Some(val);
                        break;
                    }
                }
            }
        }
    }

    UserInfo {
        display_name,
        user_id,
        acs_token_present: acs_present || extract_acs_token(html).is_some(),
        source: "html",
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CourseEntry {
    pub course_id: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub teacher: Option<String>,
}

pub fn extract_course_id_from_url(url: &str) -> Option<String> {
    if let Some(idx) = url.find("course.php/") {
        let rest = &url[idx + "course.php/".len()..];
        let seg = rest.split(['/', '?', '#', '&']).next().unwrap_or("").trim();
        if !seg.is_empty() && !seg.eq_ignore_ascii_case("login.php") {
            return Some(seg.to_string());
        }
    }
    extract_query_param(url, "courseid")
        .or_else(|| extract_query_param(url, "course_id"))
        .or_else(|| extract_query_param(url, "course"))
}

pub fn extract_query_param(url: &str, param: &str) -> Option<String> {
    let needle = format!("{param}=");
    let mut rest = url;
    while let Some(idx) = rest.find(&needle) {
        let ok_prefix = idx == 0 || matches!(rest.as_bytes()[idx - 1], b'?' | b'&' | b';');
        let tail = &rest[idx + needle.len()..];
        if ok_prefix {
            let end = tail
                .find(['&', '#', ' ', '\t', '\r', '\n'])
                .unwrap_or(tail.len());
            let val = tail[..end].trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
        rest = tail;
    }
    None
}

pub fn parse_courses(html: &str) -> Vec<CourseEntry> {
    let mut seen = Vec::new();
    let mut out = Vec::new();

    // First scan tables to capture schedule/teacher columns when present.
    for table in extract_tables(html) {
        for row in table.rows {
            for (ci, cell) in row.iter().enumerate() {
                for link in &cell.links {
                    if let Some(cid) = extract_course_id_from_url(&link.href)
                        && !seen.contains(&cid)
                    {
                        let title = if link.text.is_empty() {
                            cell.text.clone()
                        } else {
                            link.text.clone()
                        };
                        let schedule = row
                            .get(ci + 1)
                            .map(|c| c.text.clone())
                            .filter(|s| !s.is_empty());
                        let teacher = row
                            .get(ci + 2)
                            .map(|c| c.text.clone())
                            .filter(|s| !s.is_empty());
                        seen.push(cid.clone());
                        out.push(CourseEntry {
                            course_id: cid,
                            title,
                            url: link.href.clone(),
                            schedule,
                            teacher,
                        });
                    }
                }
            }
        }
    }

    // Fallback scan for any course links outside tables.
    for link in extract_links(html) {
        if let Some(cid) = extract_course_id_from_url(&link.href)
            && !seen.contains(&cid)
        {
            seen.push(cid.clone());
            out.push(CourseEntry {
                course_id: cid,
                title: link.text,
                url: link.href,
                schedule: None,
                teacher: None,
            });
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct AnnouncementEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub course: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

fn looks_like_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && matches!(b[4], b'/' | b'-')
        && b[5..7].iter().all(u8::is_ascii_digit)
        && matches!(b[7], b'/' | b'-')
        && b[8..10].iter().all(u8::is_ascii_digit)
}

pub fn find_date_in_text(s: &str) -> Option<String> {
    for (start, _) in s.char_indices() {
        let slice = &s[start..];
        if looks_like_date(slice) {
            let mut end = start + 10;
            // Include optional time ` HH:MM`
            if slice.len() >= 16
                && slice.as_bytes()[10] == b' '
                && slice.as_bytes()[11..13].iter().all(u8::is_ascii_digit)
                && slice.as_bytes()[13] == b':'
                && slice.as_bytes()[14..16].iter().all(u8::is_ascii_digit)
            {
                end = start + 16;
            }
            return Some(s[start..end].to_string());
        }
    }
    None
}

pub fn parse_announcements(html: &str) -> Vec<AnnouncementEntry> {
    let mut out = Vec::new();
    for table in extract_tables(html) {
        let header_joined = table.headers.join(" ");
        let is_news_table = header_joined.contains("お知らせ")
            || header_joined.contains("件名")
            || header_joined.contains("日時")
            || header_joined.contains("日付")
            || header_joined.to_ascii_lowercase().contains("news")
            || header_joined.to_ascii_lowercase().contains("info");
        for row in table.rows {
            if row.is_empty() {
                continue;
            }
            let joined = row
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let has_news_link = row.iter().any(|c| {
                c.links.iter().any(|l| {
                    let h = l.href.to_ascii_lowercase();
                    h.contains("news") || h.contains("info") || h.contains("notice")
                })
            });
            if !is_news_table && !has_news_link && !joined.contains("お知らせ") {
                continue;
            }
            let date = row.iter().find_map(|c| find_date_in_text(&c.text));
            let first_link = row.iter().flat_map(|c| c.links.iter()).next();
            let title = first_link
                .map(|l| l.text.clone())
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    row.iter()
                        .map(|c| c.text.clone())
                        .find(|t| !t.is_empty() && Some(t) != date.as_ref())
                })
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let url = first_link.map(|l| l.href.clone());
            let id = url.as_deref().and_then(|u| {
                extract_query_param(u, "id").or_else(|| extract_query_param(u, "news_id"))
            });
            let course = row
                .iter()
                .find(|c| !c.text.is_empty() && c.text != title && Some(&c.text) != date.as_ref())
                .map(|c| c.text.clone());
            out.push(AnnouncementEntry {
                id,
                title,
                date,
                course,
                url,
            });
        }
    }
    if out.is_empty() {
        for link in extract_links(html) {
            let h = link.href.to_ascii_lowercase();
            if (h.contains("news") || h.contains("info.php") || h.contains("notice"))
                && !link.text.is_empty()
            {
                let id = extract_query_param(&link.href, "id")
                    .or_else(|| extract_query_param(&link.href, "news_id"));
                out.push(AnnouncementEntry {
                    id,
                    title: link.text,
                    date: None,
                    course: None,
                    url: Some(link.href),
                });
            }
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct CourseContentItem {
    pub kind: &'static str,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contents_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_contents_id: Option<String>,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
}

pub fn classify_content_kind(url: &str, title: &str, context: &str) -> &'static str {
    let url_l = url.to_ascii_lowercase();
    let combined = format!("{title} {context}");
    let combined_l = combined.to_ascii_lowercase();

    if url_l.contains("enquete")
        || url_l.contains("survey")
        || combined.contains("アンケート")
        || combined_l.contains("survey")
    {
        "survey"
    } else if url_l.contains("report")
        || combined.contains("レポート")
        || combined.contains("課題")
        || combined_l.contains("report")
        || combined_l.contains("assignment")
    {
        "report"
    } else if url_l.contains("qstn")
        || url_l.contains("quiz")
        || url_l.contains("test")
        || combined.contains("小テスト")
        || combined.contains("テスト")
        || combined.contains("確認テスト")
        || combined_l.contains("quiz")
    {
        "quiz"
    } else if url_l.contains("txtbk")
        || url_l.contains("material")
        || url_l.contains("download")
        || url_l.contains("loadit")
        || url_l.contains("show_info")
        || combined.contains("資料")
        || combined.contains("教材")
        || combined.contains("教科書")
        || combined.contains("講義")
        || combined_l.contains(".pdf")
    {
        "material"
    } else {
        "other"
    }
}

fn is_content_link(href: &str) -> bool {
    let h = href.to_ascii_lowercase();
    h.contains("do_contents.php")
        || h.contains("txtbk_frame.php")
        || h.contains("txtbk_show")
        || h.contains("qstn_frame.php")
        || h.contains("qstn_contents")
        || h.contains("show_info.php")
        || h.contains("loadit.php")
        || h.contains("report")
        || h.contains("enquete")
        || h.contains("survey")
        || h.contains("contents_id=")
        || h.contains("set_contents_id=")
        || h.contains("download.php")
}

fn extract_status_from_text(text: &str) -> Option<String> {
    for kw in [
        "提出済",
        "未提出",
        "再提出",
        "採点済",
        "受験済",
        "未受験",
        "回答済",
        "未回答",
        "一時保存",
        "完了",
        "進行中",
    ] {
        if text.contains(kw) {
            return Some(kw.to_string());
        }
    }
    None
}

pub fn parse_course_contents(html: &str) -> Vec<CourseContentItem> {
    let mut seen_urls = Vec::new();
    let mut out = Vec::new();

    for table in extract_tables(html) {
        for row in table.rows {
            let row_text = row
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            for cell in &row {
                for link in &cell.links {
                    if !is_content_link(&link.href) || seen_urls.contains(&link.href) {
                        continue;
                    }
                    let contents_id = extract_query_param(&link.href, "contents_id")
                        .or_else(|| extract_query_param(&link.href, "id"));
                    let set_contents_id = extract_query_param(&link.href, "set_contents_id");
                    let title = if link.text.is_empty() {
                        cell.text.clone()
                    } else {
                        link.text.clone()
                    };
                    let kind = classify_content_kind(&link.href, &title, &row_text);
                    let status = extract_status_from_text(&row_text);
                    let deadline = find_date_in_text(&row_text);
                    seen_urls.push(link.href.clone());
                    out.push(CourseContentItem {
                        kind,
                        title,
                        contents_id,
                        set_contents_id,
                        url: link.href.clone(),
                        status,
                        deadline,
                    });
                }
            }
        }
    }

    for link in extract_links(html) {
        if !is_content_link(&link.href) || seen_urls.contains(&link.href) {
            continue;
        }
        let contents_id = extract_query_param(&link.href, "contents_id")
            .or_else(|| extract_query_param(&link.href, "id"));
        let set_contents_id = extract_query_param(&link.href, "set_contents_id");
        let kind = classify_content_kind(&link.href, &link.text, "");
        seen_urls.push(link.href.clone());
        out.push(CourseContentItem {
            kind,
            title: link.text,
            contents_id,
            set_contents_id,
            url: link.href,
            status: None,
            deadline: None,
        });
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct MaterialDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub text: String,
    pub attachments: Vec<HtmlLink>,
    pub frames: Vec<String>,
    pub source_url: String,
}

fn is_attachment_link(link: &HtmlLink) -> bool {
    let h = link.href.to_ascii_lowercase();
    h.contains("download")
        || h.contains("loadit.php")
        || h.contains("attach")
        || h.ends_with(".pdf")
        || h.ends_with(".pptx")
        || h.ends_with(".ppt")
        || h.ends_with(".docx")
        || h.ends_with(".doc")
        || h.ends_with(".xlsx")
        || h.ends_with(".zip")
        || h.ends_with(".csv")
}

pub fn parse_material_detail(html: &str, source_url: &str, frames: Vec<String>) -> MaterialDetail {
    let attachments = extract_links(html)
        .into_iter()
        .filter(is_attachment_link)
        .collect();
    MaterialDetail {
        title: extract_title(html),
        text: extract_text(html),
        attachments,
        frames,
        source_url: source_url.to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FormSummary {
    pub action: String,
    pub method: String,
    pub enctype: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_field: Option<String>,
    pub field_names: Vec<String>,
}

impl From<&HtmlForm> for FormSummary {
    fn from(f: &HtmlForm) -> Self {
        let field_names = f
            .fields
            .iter()
            .filter(|fd| !fd.name.is_empty())
            .map(|fd| fd.name.clone())
            .collect();
        Self {
            action: f.action.clone(),
            method: f.method.clone(),
            enctype: f.enctype.clone(),
            text_field: f.find_textarea_name(),
            file_field: f.find_file_input_name(),
            field_names,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReportDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub instructions: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
    pub attachments: Vec<HtmlLink>,
    pub forms: Vec<FormSummary>,
    pub frames: Vec<String>,
    pub source_url: String,
}

pub fn parse_report_detail(html: &str, source_url: &str, frames: Vec<String>) -> ReportDetail {
    let text = extract_text(html);
    let forms = extract_forms(html).iter().map(FormSummary::from).collect();
    let attachments = extract_links(html)
        .into_iter()
        .filter(is_attachment_link)
        .collect();
    ReportDetail {
        title: extract_title(html),
        status: extract_status_from_text(&text),
        deadline: find_date_in_text(&text),
        instructions: text,
        attachments,
        forms,
        frames,
        source_url: source_url.to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct QuestionField {
    pub name: String,
    pub field_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SelectOption>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssessmentDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
    pub fields: Vec<QuestionField>,
    pub forms: Vec<FormSummary>,
    pub frames: Vec<String>,
    pub source_url: String,
}

pub fn parse_assessment_detail(
    html: &str,
    source_url: &str,
    frames: Vec<String>,
) -> AssessmentDetail {
    let text = extract_text(html);
    let parsed_forms = extract_forms(html);
    let mut fields = Vec::new();
    for form in &parsed_forms {
        for f in &form.fields {
            if f.name.is_empty()
                || matches!(
                    f.input_type.as_str(),
                    "hidden" | "submit" | "button" | "reset"
                )
            {
                continue;
            }
            fields.push(QuestionField {
                name: f.name.clone(),
                field_type: f.input_type.clone(),
                value: if f.value.is_empty() {
                    None
                } else {
                    Some(f.value.clone())
                },
                checked: if matches!(f.input_type.as_str(), "radio" | "checkbox") {
                    Some(f.checked)
                } else {
                    None
                },
                options: f.options.clone(),
            });
        }
    }
    AssessmentDetail {
        title: extract_title(html),
        status: extract_status_from_text(&text),
        deadline: find_date_in_text(&text),
        text,
        fields,
        forms: parsed_forms.iter().map(FormSummary::from).collect(),
        frames,
        source_url: source_url.to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GradeEntry {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub columns: Vec<String>,
}

pub fn parse_grades(html: &str) -> Vec<GradeEntry> {
    let mut out = Vec::new();
    for table in extract_tables(html) {
        for row in table.rows {
            if row.is_empty() {
                continue;
            }
            let columns: Vec<String> = row.iter().map(|c| c.text.clone()).collect();
            let title = columns
                .iter()
                .find(|s| !s.is_empty())
                .cloned()
                .unwrap_or_default();
            if title.is_empty() {
                continue;
            }
            let joined = columns.join(" ");
            let score = columns
                .iter()
                .skip(1)
                .find(|c| {
                    let s = c.trim();
                    !s.is_empty()
                        && (s.contains('/')
                            || s.contains('点')
                            || s.contains('%')
                            || s.chars().all(|ch| ch.is_ascii_digit() || ch == '.'))
                })
                .cloned();
            let status = extract_status_from_text(&joined);
            let updated_at = find_date_in_text(&joined);
            out.push(GradeEntry {
                title,
                score,
                status,
                updated_at,
                columns,
            });
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    pub unread: bool,
    pub url: String,
}

pub fn parse_messages(html: &str) -> Vec<MessageEntry> {
    let mut out = Vec::new();
    for table in extract_tables(html) {
        for row in table.rows {
            let link = row.iter().flat_map(|c| c.links.iter()).find(|l| {
                let h = l.href.to_ascii_lowercase();
                h.contains("msg") || h.contains("message")
            });
            let Some(link) = link else {
                continue;
            };
            let joined = row
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let unread = joined.contains("未読");
            let date = row.iter().find_map(|c| find_date_in_text(&c.text));
            let sender = row
                .iter()
                .find(|c| {
                    !c.text.is_empty()
                        && c.text != link.text
                        && Some(&c.text) != date.as_ref()
                        && c.text != "未読"
                        && c.text != "既読"
                })
                .map(|c| c.text.clone());
            let id = extract_query_param(&link.href, "id")
                .or_else(|| extract_query_param(&link.href, "msg_id"));
            out.push(MessageEntry {
                id,
                subject: link.text.clone(),
                sender,
                date,
                unread,
                url: link.href.clone(),
            });
        }
    }
    if out.is_empty() {
        for link in extract_links(html) {
            let h = link.href.to_ascii_lowercase();
            if (h.contains("msg_view") || h.contains("msg_read") || h.contains("message.php"))
                && !link.text.is_empty()
            {
                let id = extract_query_param(&link.href, "id")
                    .or_else(|| extract_query_param(&link.href, "msg_id"));
                out.push(MessageEntry {
                    id,
                    subject: link.text,
                    sender: None,
                    date: None,
                    unread: false,
                    url: link.href,
                });
            }
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub body: String,
    pub attachments: Vec<HtmlLink>,
    pub forms: Vec<FormSummary>,
    pub source_url: String,
}

pub fn parse_message_detail(html: &str, source_url: &str) -> MessageDetail {
    MessageDetail {
        subject: extract_title(html),
        body: extract_text(html),
        attachments: extract_links(html)
            .into_iter()
            .filter(is_attachment_link)
            .collect(),
        forms: extract_forms(html).iter().map(FormSummary::from).collect(),
        source_url: source_url.to_string(),
    }
}
