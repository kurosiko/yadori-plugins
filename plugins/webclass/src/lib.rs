pub mod html;
pub mod tools;
pub mod webclass;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiWebClassHttp;

#[cfg(target_arch = "wasm32")]
impl webclass::HttpClient for WasiWebClassHttp {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> Result<webclass::HttpResp, String> {
        let borrowed: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let resp = yadori_plugin_sdk::http::request(method, url, &borrowed, body)?;
        Ok(webclass::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: webclass::SiteSlot) -> webclass::WebClassCredentials {
    let (cookie_key, user_key, pass_key, api_key) = slot.secret_keys();
    webclass::WebClassCredentials {
        session_cookie: yadori_plugin_sdk::secrets::get(cookie_key),
        username: yadori_plugin_sdk::secrets::get(user_key),
        password: yadori_plugin_sdk::secrets::get(pass_key),
        api_token: yadori_plugin_sdk::secrets::get(api_key),
    }
}

pub struct WebClassPlugin;

impl ToolHandler for WebClassPlugin {
    fn list_tools() -> Vec<ToolDef> {
        tools::list_tools()
    }

    fn call_tool(
        name: String,
        arguments: String,
        _ctx: CallContext,
    ) -> Result<CallResult, ToolError> {
        #[cfg(target_arch = "wasm32")]
        {
            let raw_cfg = yadori_plugin_sdk::config::get();
            let config: webclass::WebClassMultiConfig =
                serde_json::from_str(&raw_cfg).map_err(|_| {
                    ToolError::NotConfigured(
                        "configure at least one WebClass site base_url in plugin configuration"
                            .into(),
                    )
                })?;
            let http = WasiWebClassHttp;
            tools::dispatch_multi_site_tool(
                &name,
                &arguments,
                &config,
                load_slot_credentials,
                &http,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (name, arguments);
            Err(ToolError::Internal(
                "host stub: use webclass::tools::dispatch_multi_site_tool in native unit tests"
                    .into(),
            ))
        }
    }
}

export_plugin!(WebClassPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};
    use yadori_plugin_sdk::Content;

    use super::html::{decode_entities, extract_acs_token, extract_frames, extract_tables};
    use super::tools::{dispatch_multi_site_tool, dispatch_tool_with_recovery, list_tools};
    use super::webclass::{
        CookieJar, HttpClient, HttpResp, SiteEntryConfig, SiteSlot, WebClassConfig,
        WebClassCredentials, WebClassError, WebClassMultiConfig, WebClassSession, base64_decode,
        build_multipart_form, encode_form,
    };

    #[derive(Debug, Clone)]
    struct RecordedReq {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    }

    type MockResponder = Box<dyn Fn(&RecordedReq) -> Result<HttpResp, String>>;

    struct MockHttp {
        calls: RefCell<Vec<RecordedReq>>,
        responder: MockResponder,
    }

    impl MockHttp {
        fn new<F>(f: F) -> Self
        where
            F: Fn(&RecordedReq) -> Result<HttpResp, String> + 'static,
        {
            Self {
                calls: RefCell::new(Vec::new()),
                responder: Box::new(f),
            }
        }
    }

    impl HttpClient for MockHttp {
        fn request(
            &self,
            method: &str,
            url: &str,
            headers: &[(String, String)],
            body: Option<&[u8]>,
        ) -> Result<HttpResp, String> {
            let rec = RecordedReq {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers.to_vec(),
                body: body.map(<[u8]>::to_vec),
            };
            let res = (self.responder)(&rec);
            self.calls.borrow_mut().push(rec);
            res
        }
    }

    fn html_resp(status: u16, body: &str) -> HttpResp {
        HttpResp {
            status,
            headers: vec![("content-type".into(), "text/html; charset=utf-8".into())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn html_resp_headers(status: u16, headers: Vec<(&str, &str)>, body: &str) -> HttpResp {
        HttpResp {
            status,
            headers: headers
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn json_resp(status: u16, value: Value) -> HttpResp {
        HttpResp {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }

    fn header_val<'a>(req: &'a RecordedReq, name: &str) -> Option<&'a str> {
        req.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn extract_text(res: &yadori_plugin_sdk::CallResult) -> &str {
        match &res.content[0] {
            Content::Text(s) => s,
            _ => panic!("expected text result"),
        }
    }

    fn default_cfg() -> WebClassConfig {
        WebClassConfig {
            base_url: "https://els.example.ac.jp/".into(),
            webclass_path: None,
        }
    }

    fn cookie_creds(cookie: &str) -> WebClassCredentials {
        WebClassCredentials {
            session_cookie: Some(cookie.into()),
            ..Default::default()
        }
    }

    // --- 1. Manifest ↔ runtime parity & security invariants ---

    #[test]
    fn manifest_matches_runtime_tools_secrets_limits_and_policies() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        let manifest_tools = manifest["tools"].as_array().unwrap();
        let runtime_tools = list_tools();
        assert_eq!(runtime_tools.len(), 24);
        assert_eq!(manifest_tools.len(), 24);

        let manifest_names: BTreeSet<&str> = manifest_tools
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        let runtime_names: BTreeSet<&str> = runtime_tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(manifest_names, runtime_names);

        let read_count = runtime_tools
            .iter()
            .filter(|t| t.annotations.read_only)
            .count();
        let write_count = runtime_tools
            .iter()
            .filter(|t| !t.annotations.read_only)
            .count();
        assert_eq!(read_count, 16);
        assert_eq!(write_count, 8);

        for tool in &runtime_tools {
            let full_name = format!("webclass__{}", tool.name);
            assert!(
                full_name.len() <= 64,
                "tool name too long: {full_name} ({})",
                full_name.len()
            );
            let schema: Value = serde_json::from_str(&tool.input_schema).unwrap();
            if tool.name == "list_sites" {
                assert!(!tool.annotations.open_world);
            } else {
                assert!(tool.annotations.open_world);
                assert_eq!(schema["properties"]["site"]["type"], "string");
            }
        }

        let secrets = manifest["secrets"].as_array().unwrap();
        assert_eq!(secrets.len(), 16);
        let declared_keys: BTreeSet<&str> = secrets
            .iter()
            .map(|s| {
                assert_eq!(s["required"], false);
                s["key"].as_str().unwrap()
            })
            .collect();
        for slot in [
            SiteSlot::Primary,
            SiteSlot::Site2,
            SiteSlot::Site3,
            SiteSlot::Site4,
        ] {
            let (c, u, p, a) = slot.secret_keys();
            assert!(declared_keys.contains(c));
            assert!(declared_keys.contains(u));
            assert!(declared_keys.contains(p));
            assert!(declared_keys.contains(a));
        }

        assert_eq!(manifest["permissions"]["notifications"], false);
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);
        assert_eq!(manifest["id"], "webclass");
        assert_eq!(manifest["version"], "0.1.0");

        for t in manifest_tools {
            let is_read = t["annotations"]["readOnlyHint"].as_bool().unwrap();
            let expected = if is_read { "allow" } else { "ask" };
            assert_eq!(t["default_policy"].as_str().unwrap(), expected);
        }
    }

    // --- 2. Multi-site routing & secret isolation ---

    #[test]
    fn multi_site_routing_list_sites_and_slot_secret_isolation() {
        let multi = WebClassMultiConfig {
            default_site: Some("grad".into()),
            site_label: Some("main".into()),
            base_url: Some("https://els-a.example.ac.jp/".into()),
            webclass_path: Some("wc-main".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("grad".into()),
                base_url: "https://els-b.example.ac.jp/".into(),
                webclass_path: Some("webclass".into()),
            }),
            site_3: None,
            site_4: None,
        };

        let cookie_a = "PHPSESSID=COOKIE_A_SECRET_111";
        let cookie_b = "PHPSESSID=COOKIE_B_SECRET_222";
        let pass_b = "PASS_B_SECRET_333";
        let api_b = "API_B_SECRET_444";

        let creds_map = BTreeMap::from([
            (SiteSlot::Primary, cookie_creds(cookie_a)),
            (
                SiteSlot::Site2,
                WebClassCredentials {
                    session_cookie: Some(cookie_b.into()),
                    username: Some("s2026".into()),
                    password: Some(pass_b.into()),
                    api_token: Some(api_b.into()),
                },
            ),
        ]);
        let creds_for = |slot: SiteSlot| creds_map.get(&slot).cloned().unwrap_or_default();

        let http = MockHttp::new(|req| {
            let cookie = header_val(req, "cookie").unwrap_or("");
            if req.url.starts_with("https://els-a.example.ac.jp/wc-main/") {
                assert!(cookie.contains("COOKIE_A_SECRET_111"));
                assert!(!cookie.contains("COOKIE_B_SECRET_222"));
                Ok(html_resp(200, "<p>ようこそ 学部太郎 さん</p>"))
            } else if req.url.starts_with("https://els-b.example.ac.jp/webclass/") {
                assert!(cookie.contains("COOKIE_B_SECRET_222"));
                assert!(!cookie.contains("COOKIE_A_SECRET_111"));
                Ok(html_resp(200, "<p>ようこそ 院生花子 さん</p>"))
            } else {
                Err(format!("unexpected url: {}", req.url))
            }
        });

        // list_sites performs 0 HTTP calls and leaks no secrets or webclass paths.
        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let listed_text = extract_text(&listed);
        assert!(!listed_text.contains(cookie_a));
        assert!(!listed_text.contains(cookie_b));
        assert!(!listed_text.contains(pass_b));
        assert!(!listed_text.contains(api_b));
        assert!(!listed_text.contains("wc-main"));
        assert!(!listed_text.contains("/webclass"));
        assert_eq!(http.calls.borrow().len(), 0);

        let listed_json: Value = serde_json::from_str(listed_text).unwrap();
        assert_eq!(listed_json["default_site"], "grad");
        assert_eq!(listed_json["sites"][0]["slot"], "primary");
        assert_eq!(listed_json["sites"][0]["alias"], "main");
        assert_eq!(listed_json["sites"][0]["host"], "els-a.example.ac.jp");
        assert_eq!(listed_json["sites"][0]["auth_mode"], "cookie");
        assert_eq!(listed_json["sites"][1]["slot"], "site_2");
        assert_eq!(listed_json["sites"][1]["alias"], "grad");
        assert_eq!(
            listed_json["sites"][1]["auth_mode"],
            "cookie+password+api_token"
        );
        assert_eq!(listed_json["sites"][1]["is_default"], true);

        // Default site -> site_2 (grad).
        let res_def =
            dispatch_multi_site_tool("get_user_info", "{}", &multi, creds_for, &http).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_def)).unwrap()["display_name"],
            "院生花子"
        );

        // Case-insensitive alias "MAIN" -> primary.
        let res_a = dispatch_multi_site_tool(
            "get_user_info",
            r#"{"site":"MAIN"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_a)).unwrap()["display_name"],
            "学部太郎"
        );

        // site_1 synonym -> primary.
        let res_s1 = dispatch_multi_site_tool(
            "get_user_info",
            r#"{"site":"site_1"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_s1)).unwrap()["display_name"],
            "学部太郎"
        );

        // Unknown site fails before HTTP and never leaks URLs or secrets.
        let err = dispatch_multi_site_tool(
            "get_user_info",
            r#"{"site":"missing"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap_err();
        let err_msg = format!("{err:?}");
        assert!(err_msg.contains("main"));
        assert!(err_msg.contains("grad"));
        assert!(!err_msg.contains("els-a.example.ac.jp"));
        assert!(!err_msg.contains(cookie_a));
        assert_eq!(http.calls.borrow().len(), 3);
    }

    #[test]
    fn duplicate_and_reserved_site_aliases_are_rejected() {
        let dup = WebClassMultiConfig {
            site_label: Some("uni".into()),
            base_url: Some("https://els-a.example.ac.jp".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("UNI".into()),
                base_url: "https://els-b.example.ac.jp".into(),
                webclass_path: None,
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = WebClassMultiConfig {
            base_url: Some("https://els-a.example.ac.jp".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                base_url: "https://els-b.example.ac.jp".into(),
                webclass_path: None,
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());

        assert!(matches!(
            WebClassMultiConfig::default().configured_sites(),
            Err(WebClassError::NotConfigured(_))
        ));
    }

    // --- 3. URL validation, pure-Rust utilities, & secret redaction ---

    #[test]
    fn url_validation_utilities_and_secret_redaction() {
        assert_eq!(
            encode_form(&[("a[0]".into(), "こんにちは world".into())]),
            "a%5B0%5D=%E3%81%93%E3%82%93%E3%81%AB%E3%81%A1%E3%81%AF%20world"
        );
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert!(base64_decode("!!!bad!!!").is_err());

        let (ct, body) = build_multipart_form(
            &[("acs_".into(), "abc123".into())],
            Some(super::webclass::MultipartFile {
                field_name: "file",
                filename: "../evil\"name.txt",
                content_type: "text/plain",
                data: b"hello report",
            }),
        );
        assert!(ct.starts_with("multipart/form-data; boundary="));
        let body_str = String::from_utf8(body).unwrap();
        assert!(body_str.contains("name=\"acs_\""));
        assert!(body_str.contains("filename=\"..evilname.txt\""));
        assert!(body_str.contains("hello report"));

        for bad_url in [
            "http://els.example.ac.jp",
            "https://user:pass@els.example.ac.jp",
            "https://els.example.ac.jp?foo=bar",
            "https://els.example.ac.jp#frag",
            "https://els.example.ac.jp /bad",
        ] {
            assert!(
                WebClassConfig {
                    base_url: bad_url.into(),
                    webclass_path: None
                }
                .normalized_base_url()
                .is_err(),
                "expected reject for {bad_url}"
            );
        }
        for bad_path in [
            "../admin",
            "https://evil.example/wc",
            "wc?x=1",
            "wc#f",
            "wc bad",
        ] {
            assert!(
                WebClassConfig {
                    base_url: "https://els.example.ac.jp".into(),
                    webclass_path: Some(bad_path.into())
                }
                .normalized_webclass_path()
                .is_err(),
                "expected reject for path {bad_path}"
            );
        }
        assert_eq!(
            WebClassConfig {
                base_url: "https://els.example.ac.jp/".into(),
                webclass_path: Some("/custom/wc/".into())
            }
            .root_url()
            .unwrap(),
            "https://els.example.ac.jp/custom/wc"
        );

        let secret_cookie = "PHPSESSID=SENTINEL_COOKIE_999";
        let secret_user = "USER_SENTINEL_888";
        let secret_pass = "PASS_SENTINEL_777";
        let secret_api = "API_SENTINEL_666";
        let creds = WebClassCredentials {
            session_cookie: Some(secret_cookie.into()),
            username: Some(secret_user.into()),
            password: Some(secret_pass.into()),
            api_token: Some(secret_api.into()),
        };
        let http = MockHttp::new(move |_| {
            Err(format!(
                "boom {secret_cookie} {secret_user} {secret_pass} {secret_api}"
            ))
        });
        let err = dispatch_tool_with_recovery("list_messages", "{}", &default_cfg(), &creds, &http)
            .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(!err_str.contains(secret_cookie));
        assert!(!err_str.contains("SENTINEL_COOKIE_999"));
        assert!(!err_str.contains(secret_user));
        assert!(!err_str.contains(secret_pass));
        assert!(!err_str.contains(secret_api));
    }

    // --- 4. acs_ token, frame following, cross-host cookie isolation, relogin & write guard ---

    #[test]
    fn acs_token_frame_following_and_cross_host_cookie_isolation() {
        let mut jar = CookieJar::new();
        jar.seed_header_for_host("els.example.ac.jp", "PHPSESSID=MAIN_TOK");
        jar.absorb_set_cookies(
            "els.example.ac.jp",
            &[
                ("Set-Cookie".into(), "WC_OK=yes123; Path=/; HttpOnly".into()),
                (
                    "Set-Cookie".into(),
                    "EVIL=leak; Domain=other.example.com".into(),
                ),
            ],
        );
        assert!(
            jar.cookie_header_for_host("els.example.ac.jp")
                .unwrap()
                .contains("WC_OK=yes123")
        );
        assert!(jar.cookie_header_for_host("other.example.com").is_none());

        assert_eq!(
            decode_entities("A &amp; B &#x3042; &#65; &nbsp; C"),
            "A & B あ A   C"
        );
        assert_eq!(
            extract_acs_token(r#"<form><input type="hidden" value="TOK123" name="acs_"></form>"#),
            Some("TOK123".into())
        );
        assert_eq!(
            extract_frames(
                r#"<frameset><frame src="txtbk_head.php"><frame src="txtbk_show_text.php"></frameset>"#
            ),
            vec!["txtbk_head.php", "txtbk_show_text.php"]
        );
        assert_eq!(
            extract_tables("<table><tr><th>項目</th><th>点</th></tr><tr><td>課題1</td><td>95/100</td></tr></table>")[0].rows[0][1].text,
            "95/100"
        );

        let http = MockHttp::new(|req| {
            if req.url == "https://els.example.ac.jp/webclass/txtbk_frame.php?contents_id=50" {
                return Ok(html_resp_headers(
                    302,
                    vec![(
                        "Location",
                        "https://els.example.ac.jp/webclass/txtbk_frame.php?contents_id=50&acs_=abc999",
                    )],
                    "",
                ));
            }
            if req.url
                == "https://els.example.ac.jp/webclass/txtbk_frame.php?contents_id=50&acs_=abc999"
            {
                return Ok(html_resp(
                    200,
                    r#"<frameset><frame src="txtbk_head.php"><frame src="txtbk_show_text.php?id=50"></frameset>"#,
                ));
            }
            if req.url == "https://els.example.ac.jp/webclass/txtbk_show_text.php?id=50&acs_=abc999"
            {
                return Ok(html_resp(
                    200,
                    r#"<html><head><title>第1回 講義資料</title></head><body><p>アルゴリズムの基礎</p><a href="download.php?f=1">講義スライド.pdf</a></body></html>"#,
                ));
            }
            if req.url.starts_with("https://evil.example/") {
                panic!("must never request cross-host url");
            }
            Err(format!("unexpected url: {}", req.url))
        });

        let session =
            WebClassSession::new(&default_cfg(), &cookie_creds("PHPSESSID=MAIN_TOK")).unwrap();
        let page = session
            .get_page(
                &http,
                "https://els.example.ac.jp/webclass/txtbk_frame.php?contents_id=50",
                true,
            )
            .unwrap();
        assert_eq!(session.acs_token().as_deref(), Some("abc999"));
        assert!(page.html.contains("アルゴリズムの基礎"));
        assert_eq!(page.frames_followed.len(), 1);

        // Cross-host redirect must be blocked immediately without sending cookies.
        let cross_http = MockHttp::new(|_| {
            Ok(html_resp_headers(
                302,
                vec![("Location", "https://evil.example/steal")],
                "",
            ))
        });
        let err = session
            .get_page(
                &cross_http,
                "https://els.example.ac.jp/webclass/index.php",
                false,
            )
            .unwrap_err();
        assert_eq!(err, WebClassError::SessionExpired { pre_dispatch: true });
        assert_eq!(cross_http.calls.borrow().len(), 1);
    }

    #[test]
    fn expired_cookie_auto_relogin_and_strict_write_pre_dispatch_guard() {
        let creds = WebClassCredentials {
            session_cookie: Some("PHPSESSID=STALE_COOKIE".into()),
            username: Some("student01".into()),
            password: Some("SECRET_PW_01".into()),
            api_token: None,
        };

        // Read tool: 302 to login.php -> relogin via login.php -> retry succeeds.
        let read_http = MockHttp::new(|req| {
            let cookie = header_val(req, "cookie").unwrap_or("");
            if req.url.ends_with("/login.php") && req.method == "GET" {
                return Ok(html_resp(
                    200,
                    r#"<form action="login.php" method="post"><input type="hidden" name="acs_" value="login_acs"><input name="username"><input type="password" name="password"><input type="submit" name="login" value="ログイン"></form>"#,
                ));
            }
            if req.url.ends_with("/login.php") && req.method == "POST" {
                let body = String::from_utf8_lossy(req.body.as_deref().unwrap());
                assert!(body.contains("acs_=login_acs"));
                assert!(body.contains("username=student01"));
                assert!(body.contains("password=SECRET_PW_01"));
                return Ok(html_resp_headers(
                    200,
                    vec![("Set-Cookie", "PHPSESSID=FRESH_COOKIE; Path=/")],
                    "<p>ようこそ テスト学生 さん</p>",
                ));
            }
            if cookie.contains("STALE_COOKIE") {
                return Ok(html_resp_headers(
                    302,
                    vec![("Location", "/webclass/login.php")],
                    "",
                ));
            }
            assert!(cookie.contains("FRESH_COOKIE"));
            Ok(html_resp(200, "<p>ようこそ テスト学生 さん</p>"))
        });

        let ok =
            dispatch_tool_with_recovery("get_user_info", "{}", &default_cfg(), &creds, &read_http)
                .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&ok)).unwrap()["display_name"],
            "テスト学生"
        );
        assert_eq!(read_http.calls.borrow().len(), 4);

        // Write tool pre-dispatch GET returns 401 -> relogin -> retry succeeds!
        let pre_write_http = MockHttp::new(|req| {
            let cookie = header_val(req, "cookie").unwrap_or("");
            if req.url.ends_with("/login.php") && req.method == "GET" {
                return Ok(html_resp(
                    200,
                    r#"<form action="login.php" method="post"><input type="hidden" name="acs_" value="l2"><input name="username"><input type="password" name="password"></form>"#,
                ));
            }
            if req.url.ends_with("/login.php") && req.method == "POST" {
                return Ok(html_resp_headers(
                    200,
                    vec![("Set-Cookie", "PHPSESSID=FRESH_WRITE; Path=/")],
                    "<p>ホーム</p>",
                ));
            }
            if req.method == "GET" && cookie.contains("STALE_COOKIE") {
                return Ok(html_resp(401, "unauthorized"));
            }
            if req.method == "GET" {
                return Ok(html_resp(
                    200,
                    r#"<form action="report_save.php" method="post"><input type="hidden" name="acs_" value="r1"><textarea name="answer"></textarea><input type="submit" name="submit" value="提出"></form>"#,
                ));
            }
            assert_eq!(req.method, "POST");
            Ok(html_resp(200, "<title>提出完了</title><p>提出済</p>"))
        });

        let ok_w = dispatch_tool_with_recovery(
            "submit_report",
            r#"{"contents_id":"900","text":"最終レポート"}"#,
            &default_cfg(),
            &creds,
            &pre_write_http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&ok_w)).unwrap()["ok"],
            true
        );
        assert_eq!(
            pre_write_http
                .calls
                .borrow()
                .iter()
                .filter(|c| c.method == "POST" && c.url.contains("report_save"))
                .count(),
            1
        );

        // Write tool final POST returns HTTP 500 (non-auth) -> MUST NOT retry / double-submit!
        let post_err_http = MockHttp::new(|req| {
            if req.method == "GET" {
                Ok(html_resp(
                    200,
                    r#"<form action="report_save.php" method="post"><input type="hidden" name="acs_" value="r2"><textarea name="answer"></textarea></form>"#,
                ))
            } else {
                Ok(html_resp(500, "internal error SECRET_PW_01"))
            }
        });
        let err = dispatch_tool_with_recovery(
            "submit_report",
            r#"{"contents_id":"900","text":"二重送信禁止"}"#,
            &default_cfg(),
            &creds,
            &post_err_http,
        )
        .unwrap_err();
        assert!(!format!("{err:?}").contains("SECRET_PW_01"));
        assert_eq!(
            post_err_http
                .calls
                .borrow()
                .iter()
                .filter(|c| c.method == "POST")
                .count(),
            1
        );
    }

    // --- 5. REST API path tests when api_token is configured ---

    #[test]
    fn rest_api_endpoints_use_bearer_token() {
        let api_tok = "WC_API_BEARER_SECRET_123";
        let creds = WebClassCredentials {
            api_token: Some(api_tok.into()),
            ..Default::default()
        };
        let http = MockHttp::new(move |req| {
            assert_eq!(
                header_val(req, "authorization"),
                Some("Bearer WC_API_BEARER_SECRET_123")
            );
            assert!(header_val(req, "cookie").is_none());
            if req.url == "https://els.example.ac.jp/webclass/api.php/rest/contents/777/scores" {
                Ok(json_resp(200, json!([{"user": "s1", "score": 92}])))
            } else if req.url == "https://els.example.ac.jp/webclass/api.php/rest/courses" {
                Ok(json_resp(200, json!([{"id": "c1", "name": "情報工学"}])))
            } else if req.url == "https://els.example.ac.jp/webclass/api.php/rest/users/me" {
                Ok(json_resp(200, json!({"id": "s1", "name": "山田太郎"})))
            } else if req.url
                == "https://els.example.ac.jp/webclass/api.php/rest/courses/c1/contents"
            {
                Ok(json_resp(200, json!([{"id": "777", "title": "第1回"}])))
            } else {
                Err(format!("unexpected api url: {}", req.url))
            }
        });

        let g = dispatch_tool_with_recovery(
            "get_grades",
            r#"{"contents_id":"777"}"#,
            &default_cfg(),
            &creds,
            &http,
        )
        .unwrap();
        let gj: Value = serde_json::from_str(extract_text(&g)).unwrap();
        assert_eq!(gj["source"], "rest_api");
        assert_eq!(gj["scores"][0]["score"], 92);

        let c = dispatch_tool_with_recovery("list_courses", "{}", &default_cfg(), &creds, &http)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&c)).unwrap()["source"],
            "rest_api"
        );

        let u = dispatch_tool_with_recovery("get_user_info", "{}", &default_cfg(), &creds, &http)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&u)).unwrap()["user"]["name"],
            "山田太郎"
        );

        let cc = dispatch_tool_with_recovery(
            "get_course_contents",
            r#"{"course_id":"c1"}"#,
            &default_cfg(),
            &creds,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&cc)).unwrap()["contents"][0]["id"],
            "777"
        );
    }

    // --- 6. All 23 WebClass HTTP tools dispatched against realistic Japanese HTML fixtures ---

    #[test]
    fn all_23_webclass_tools_dispatch_with_japanese_html_fixtures() {
        let http = MockHttp::new(|req| {
            let u = &req.url;
            let body = if u.contains("index.php") {
                r#"<html><body>
                    <p>ようこそ 情報太郎 さん</p>
                    <p>学籍番号: 26A0001</p>
                    <table>
                      <tr><th>お知らせ</th><th>日時</th></tr>
                      <tr><td><a href="news_view.php?id=11">休講のお知らせ</a></td><td>2026/12/20 09:00</td></tr>
                    </table>
                    <table>
                      <tr><th>コース</th><th>時限</th><th>担当</th></tr>
                      <tr><td><a href="/webclass/course.php/CS101/">情報工学概論</a></td><td>月1</td><td>佐藤教授</td></tr>
                    </table>
                </body></html>"#
            } else if u.contains("course.php/CS101") {
                r#"<html><body><table>
                    <tr><th>種別</th><th>教材・課題</th><th>状態</th><th>期限</th></tr>
                    <tr><td>資料</td><td><a href="/webclass/txtbk_frame.php?contents_id=1">第1回 講義資料</a></td><td>完了</td><td>-</td></tr>
                    <tr><td>レポート</td><td><a href="/webclass/do_contents.php?contents_id=2">レポート課題1</a></td><td>未提出</td><td>2026/12/31 23:59</td></tr>
                    <tr><td>小テスト</td><td><a href="/webclass/qstn_frame.php?contents_id=3">確認小テスト1</a></td><td>未受験</td><td>2026/12/28 23:59</td></tr>
                    <tr><td>アンケート</td><td><a href="/webclass/qstn_frame.php?contents_id=4">授業アンケート</a></td><td>未回答</td><td>2027/01/10 23:59</td></tr>
                </table></body></html>"#
            } else if u.contains("txtbk_frame.php") {
                r#"<frameset><frame src="txtbk_head.php"><frame src="txtbk_show_text.php?contents_id=1"></frameset>"#
            } else if u.contains("txtbk_show_text.php") {
                r#"<html><head><title>第1回 講義資料</title></head><body><p>コンピュータの構成要素</p><a href="download.php?file=slide1.pdf">スライドPDF</a></body></html>"#
            } else if u.contains("do_contents.php") || u.contains("report_submit.php") {
                if req.method == "POST" {
                    r#"<html><head><title>レポート受付</title></head><body><p>提出済</p></body></html>"#
                } else {
                    r#"<html><head><title>レポート課題1</title></head><body>
                        <p>未提出 締切 2026/12/31 23:59</p>
                        <form action="report_submit.php" method="post" enctype="multipart/form-data">
                          <input type="hidden" name="acs_" value="rep_acs">
                          <input type="hidden" name="contents_id" value="2">
                          <textarea name="report_body"></textarea>
                          <input type="file" name="report_file">
                          <input type="submit" name="save_draft" value="一時保存">
                          <input type="submit" name="do_submit" value="提出">
                          <input type="submit" name="do_upload" value="添付">
                        </form>
                    </body></html>"#
                }
            } else if u.contains("qstn_frame.php") {
                r#"<frameset><frame src="qstn_head.php"><frame src="qstn_contents.php"></frameset>"#
            } else if u.contains("qstn_contents.php") || u.contains("qstn_post.php") {
                if req.method == "POST" {
                    r#"<html><head><title>完了</title></head><body><p>受験済</p></body></html>"#
                } else {
                    r#"<html><head><title>確認問題</title></head><body>
                        <p>未受験</p>
                        <form action="qstn_post.php" method="post">
                          <input type="hidden" name="acs_" value="q_acs">
                          <input type="radio" name="q1" value="A">
                          <select name="q2"><option value="1">良い</option><option value="2" selected>とても良い</option></select>
                          <input type="submit" name="start_btn" value="開始">
                          <input type="submit" name="save_btn" value="一時保存">
                          <input type="submit" name="finish_btn" value="提出">
                        </form>
                    </body></html>"#
                }
            } else if u.contains("score.php") {
                r#"<html><body><table>
                    <tr><th>項目</th><th>得点</th><th>状態</th></tr>
                    <tr><td>レポート1</td><td>88/100</td><td>採点済</td></tr>
                </table></body></html>"#
            } else if u.contains("msg_list.php") {
                r#"<html><body><table>
                    <tr><th>状態</th><th>件名</th><th>差出人</th><th>日時</th></tr>
                    <tr><td>未読</td><td><a href="msg_view.php?id=55">課題について</a></td><td>佐藤教授</td><td>2026/12/22 10:15</td></tr>
                </table></body></html>"#
            } else if u.contains("msg_view.php") || u.contains("send_msg.php") {
                if req.method == "POST" {
                    r#"<html><head><title>送信完了</title></head><body><p>送信しました</p></body></html>"#
                } else {
                    r#"<html><head><title>課題について</title></head><body>
                        <p>本文テスト</p>
                        <form action="send_msg.php" method="post">
                          <input type="hidden" name="acs_" value="m_acs">
                          <input type="text" name="to" value="sato">
                          <input type="text" name="subject" value="Re: 課題について">
                          <textarea name="body"></textarea>
                          <input type="submit" name="send_btn" value="送信">
                        </form>
                    </body></html>"#
                }
            } else {
                return Err(format!("unexpected fixture url: {u}"));
            };
            Ok(html_resp(200, body))
        });

        let creds = cookie_creds("PHPSESSID=FIXTURE_TOK");
        let cases = vec![
            ("get_user_info", "{}"),
            ("list_courses", "{}"),
            ("list_announcements", "{}"),
            ("get_course_contents", r#"{"course_id":"CS101"}"#),
            ("list_course_materials", r#"{"course_id":"CS101"}"#),
            (
                "get_material_content",
                r#"{"course_id":"CS101","contents_id":"1"}"#,
            ),
            ("list_reports", r#"{"course_id":"CS101"}"#),
            (
                "get_report_detail",
                r#"{"course_id":"CS101","contents_id":"2"}"#,
            ),
            ("list_quizzes", r#"{"course_id":"CS101"}"#),
            (
                "get_quiz_detail",
                r#"{"course_id":"CS101","contents_id":"3"}"#,
            ),
            ("list_surveys", r#"{"course_id":"CS101"}"#),
            (
                "get_survey_detail",
                r#"{"course_id":"CS101","contents_id":"4"}"#,
            ),
            ("get_grades", r#"{"course_id":"CS101","use_api":false}"#),
            ("list_messages", r#"{"folder":"inbox"}"#),
            ("get_message_detail", r#"{"message_id":"55"}"#),
            (
                "save_report_draft",
                r#"{"course_id":"CS101","contents_id":"2","text":"下書き本文"}"#,
            ),
            (
                "submit_report",
                r#"{"course_id":"CS101","contents_id":"2","text":"提出本文","filename":"rep.txt","filecontent_base64":"aGVsbG8=","content_type":"text/plain"}"#,
            ),
            (
                "upload_report_file",
                r#"{"course_id":"CS101","contents_id":"2","filename":"attach.pdf","filecontent_base64":"JVBERg=="}"#,
            ),
            ("start_quiz", r#"{"course_id":"CS101","contents_id":"3"}"#),
            (
                "save_quiz_answers",
                r#"{"course_id":"CS101","contents_id":"3","answers":[{"name":"q1","value":"A"}]}"#,
            ),
            (
                "finish_quiz",
                r#"{"course_id":"CS101","contents_id":"3","answers":[{"name":"q1","value":"A"}],"confirm":true}"#,
            ),
            (
                "submit_survey",
                r#"{"course_id":"CS101","contents_id":"4","answers":[{"name":"q2","value":"2"}]}"#,
            ),
            (
                "send_message",
                r#"{"to":"sato","subject":"質問","body":"よろしくお願いします","reply_to_id":"55"}"#,
            ),
        ];
        assert_eq!(cases.len(), 23);

        for (tool, args) in cases {
            let res = dispatch_tool_with_recovery(tool, args, &default_cfg(), &creds, &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error, "tool {tool} returned error");
        }

        // Verify multipart upload actually sent boundary + decoded content.
        let calls = http.calls.borrow();
        let report_post = calls
            .iter()
            .find(|c| {
                c.method == "POST"
                    && c.url.contains("report_submit.php")
                    && header_val(c, "content-type")
                        .is_some_and(|ct| ct.contains("multipart/form-data"))
            })
            .expect("expected multipart POST for submit_report");
        let body_str = String::from_utf8_lossy(report_post.body.as_deref().unwrap());
        assert!(body_str.contains("filename=\"rep.txt\""));
        assert!(body_str.contains("hello"));
        assert!(body_str.contains("提出本文"));
    }
}
