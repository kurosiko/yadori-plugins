pub mod html;
pub mod manaba;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiManabaHttp;

#[cfg(target_arch = "wasm32")]
impl manaba::HttpClient for WasiManabaHttp {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<manaba::HttpResp, String> {
        let resp = yadori_plugin_sdk::http::request(method, url, headers, body)?;
        Ok(manaba::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: manaba::SiteSlot) -> manaba::ManabaCredentials {
    let (cookie_key, user_key, pass_key) = slot.secret_keys();
    manaba::ManabaCredentials {
        session_cookie: yadori_plugin_sdk::secrets::get(cookie_key),
        username: yadori_plugin_sdk::secrets::get(user_key),
        password: yadori_plugin_sdk::secrets::get(pass_key),
    }
}

pub struct ManabaPlugin;

impl ToolHandler for ManabaPlugin {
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
            let config: manaba::ManabaMultiConfig =
                serde_json::from_str(&raw_cfg).map_err(|_| {
                    ToolError::NotConfigured(
                        "configure at least one manaba site base_url in plugin configuration"
                            .into(),
                    )
                })?;
            let http = WasiManabaHttp;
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
                "host stub: use manaba::tools::dispatch_multi_site_tool in native unit tests"
                    .into(),
            ))
        }
    }
}

export_plugin!(ManabaPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;
    use yadori_plugin_sdk::Content;

    use super::html;
    use super::manaba::{
        CookieJar, HttpClient, HttpResp, ManabaConfig, ManabaCredentials, ManabaError,
        ManabaMultiConfig, MultipartFile, SiteEntryConfig, SiteSlot, base64_decode, base64_encode,
        build_multipart, encode_form, login_with_password, resolve_same_host_url, validate_ct_path,
        validate_id,
    };
    use super::tools::{dispatch_multi_site_tool, dispatch_tool_with_recovery, list_tools};

    #[derive(Debug, Clone)]
    struct RecordedCall {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    type MockResponder =
        Box<dyn Fn(&str, &str, &[(&str, &str)], Option<&[u8]>) -> Result<HttpResp, String>>;

    struct MockHttp {
        calls: RefCell<Vec<RecordedCall>>,
        responder: MockResponder,
    }

    impl MockHttp {
        fn new<F>(f: F) -> Self
        where
            F: Fn(&str, &str, &[(&str, &str)], Option<&[u8]>) -> Result<HttpResp, String> + 'static,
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
            headers: &[(&str, &str)],
            body: Option<&[u8]>,
        ) -> Result<HttpResp, String> {
            self.calls.borrow_mut().push(RecordedCall {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                body: body.map(<[u8]>::to_vec).unwrap_or_default(),
            });
            (self.responder)(method, url, headers, body)
        }
    }

    fn html_resp(status: u16, body: &str) -> HttpResp {
        HttpResp {
            status,
            headers: vec![("content-type".into(), "text/html; charset=utf-8".into())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn redirect_resp(status: u16, location: &str, set_cookies: &[&str]) -> HttpResp {
        let mut headers = vec![("location".into(), location.into())];
        for c in set_cookies {
            headers.push(("set-cookie".into(), (*c).into()));
        }
        HttpResp {
            status,
            headers,
            body: Vec::new(),
        }
    }

    fn cfg() -> ManabaConfig {
        ManabaConfig {
            base_url: "https://manaba.example.edu/".into(),
            ct_path: None,
        }
    }

    fn extract_text(res: &yadori_plugin_sdk::CallResult) -> &str {
        match &res.content[0] {
            Content::Text(s) => s,
            _ => panic!("expected text result"),
        }
    }

    fn find_header<'a>(call: &'a RecordedCall, name: &str) -> Option<&'a str> {
        call.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    // 1. Manifest ↔ runtime parity & policy/limits/secrets/tool-name checks
    #[test]
    fn manifest_matches_runtime_tools_secrets_limits_and_policies() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        assert_eq!(manifest["id"], "manaba");
        assert_eq!(manifest["version"], "0.1.0");
        assert_eq!(manifest["permissions"]["notifications"], false);
        assert_eq!(manifest["permissions"]["storage"]["kind"], "private");
        assert_eq!(manifest["permissions"]["storage"]["quota_mb"], 10);
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);

        let manifest_tools = manifest["tools"].as_array().unwrap();
        let runtime_tools = list_tools();
        assert_eq!(runtime_tools.len(), 28);
        assert_eq!(manifest_tools.len(), 28);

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
        assert_eq!(read_count, 18);
        assert_eq!(write_count, 10);

        for tool in &runtime_tools {
            assert!(
                format!("manaba__{}", tool.name).len() <= 64,
                "tool name too long: {}",
                tool.name
            );
            let schema: Value = serde_json::from_str(&tool.input_schema).unwrap();
            if tool.name == "list_sites" {
                assert!(!tool.annotations.open_world);
            } else {
                assert_eq!(schema["properties"]["site"]["type"], "string");
            }
        }

        // Manifest annotation & default_policy parity with runtime
        for mt in manifest_tools {
            let name = mt["name"].as_str().unwrap();
            let rt = runtime_tools.iter().find(|t| t.name == name).unwrap();
            assert_eq!(mt["annotations"]["readOnlyHint"], rt.annotations.read_only);
            assert_eq!(
                mt["annotations"]["destructiveHint"],
                rt.annotations.destructive
            );
            assert_eq!(
                mt["annotations"]["idempotentHint"],
                rt.annotations.idempotent
            );
            assert_eq!(
                mt["annotations"]["openWorldHint"],
                rt.annotations.open_world
            );
            let expected_policy = if rt.annotations.read_only {
                "allow"
            } else {
                "ask"
            };
            assert_eq!(mt["default_policy"], expected_policy);
        }

        let secrets = manifest["secrets"].as_array().unwrap();
        assert_eq!(secrets.len(), 12);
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
            let (c, u, p) = slot.secret_keys();
            assert!(declared_keys.contains(c));
            assert!(declared_keys.contains(u));
            assert!(declared_keys.contains(p));
        }

        // config_schema depth <= 1 and no arrays
        let props = manifest["config_schema"]["properties"].as_object().unwrap();
        for (_k, v) in props {
            assert_ne!(v["type"], "array");
            if let Some(sub) = v.get("properties").and_then(Value::as_object) {
                for (_sk, sv) in sub {
                    assert_ne!(sv["type"], "object");
                    assert_ne!(sv["type"], "array");
                }
            }
        }
    }

    // 2. Multi-site routing, secret isolation, duplicate/reserved alias rejection
    #[test]
    fn multi_site_routing_list_sites_and_secret_isolation() {
        let multi = ManabaMultiConfig {
            default_site: Some("grad".into()),
            site_label: Some("undergrad".into()),
            base_url: Some("https://manaba-a.example.edu/".into()),
            ct_path: Some("ct-a".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("grad".into()),
                base_url: "https://manaba-b.example.edu/portal".into(),
                ct_path: Some("customct".into()),
            }),
            site_3: None,
            site_4: None,
        };

        let cookie_a = "sessionid=COOKIE_A_SECRET_111";
        let cookie_b = "sessionid=COOKIE_B_SECRET_222";
        let pass_b = "PASS_B_SECRET_333";

        let creds_map = BTreeMap::from([
            (
                SiteSlot::Primary,
                ManabaCredentials {
                    session_cookie: Some(cookie_a.into()),
                    username: None,
                    password: None,
                },
            ),
            (
                SiteSlot::Site2,
                ManabaCredentials {
                    session_cookie: Some(cookie_b.into()),
                    username: Some("grad-user".into()),
                    password: Some(pass_b.into()),
                },
            ),
        ]);
        let creds_for = |slot: SiteSlot| creds_map.get(&slot).cloned().unwrap_or_default();

        let http = MockHttp::new(|_method, url, headers, _body| {
            let ck = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v)
                .unwrap_or("");
            if url.starts_with("https://manaba-a.example.edu/ct-a/") {
                assert_eq!(ck, "sessionid=COOKIE_A_SECRET_111");
                Ok(html_resp(
                    200,
                    r#"<html><div id="mylink">学部太郎</div></html>"#,
                ))
            } else if url.starts_with("https://manaba-b.example.edu/portal/customct/") {
                assert_eq!(ck, "sessionid=COOKIE_B_SECRET_222");
                Ok(html_resp(
                    200,
                    r#"<html><div id="mylink">院生花子</div></html>"#,
                ))
            } else {
                Err(format!("unexpected url: {url}"))
            }
        });

        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let text = extract_text(&listed);
        assert!(!text.contains("COOKIE_A_SECRET_111"));
        assert!(!text.contains("COOKIE_B_SECRET_222"));
        assert!(!text.contains(pass_b));
        assert!(!text.contains("/portal"));
        assert!(!text.contains("ct-a"));
        assert!(!text.contains("customct"));
        let j: Value = serde_json::from_str(text).unwrap();
        assert_eq!(j["default_site"], "grad");
        assert_eq!(j["sites"][0]["slot"], "primary");
        assert_eq!(j["sites"][0]["auth_mode"], "cookie");
        assert_eq!(j["sites"][1]["slot"], "site_2");
        assert_eq!(j["sites"][1]["auth_mode"], "cookie+password");
        assert_eq!(j["sites"][1]["is_default"], true);
        assert_eq!(http.calls.borrow().len(), 0);

        // Default site routes to site_2
        let def =
            dispatch_multi_site_tool("get_user_info", "{}", &multi, creds_for, &http).unwrap();
        assert!(extract_text(&def).contains("院生花子"));

        // Case-insensitive alias routes to primary
        let u = dispatch_multi_site_tool(
            "get_user_info",
            r#"{"site":"UNDERGRAD"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert!(extract_text(&u).contains("学部太郎"));

        // site_1 synonym routes to primary
        let s1 = dispatch_multi_site_tool(
            "get_user_info",
            r#"{"site":"site_1"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert!(extract_text(&s1).contains("学部太郎"));

        // Unknown site fails before HTTP and leaks no URLs/secrets
        let err = dispatch_multi_site_tool(
            "get_user_info",
            r#"{"site":"missing"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap_err();
        let err_msg = format!("{err:?}");
        assert!(err_msg.contains("undergrad"));
        assert!(err_msg.contains("grad"));
        assert!(!err_msg.contains("manaba-a.example.edu"));
        assert!(!err_msg.contains("COOKIE_A_SECRET_111"));
        assert_eq!(http.calls.borrow().len(), 3);

        // Duplicate & reserved aliases rejected
        let dup = ManabaMultiConfig {
            site_label: Some("uni".into()),
            base_url: Some("https://a.example.edu".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("UNI".into()),
                base_url: "https://b.example.edu".into(),
                ct_path: None,
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = ManabaMultiConfig {
            base_url: Some("https://a.example.edu".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                base_url: "https://b.example.edu".into(),
                ct_path: None,
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());
    }

    // 3. URL validation, utilities, cookie/redirect safety, secret redaction
    #[test]
    fn url_validation_utilities_redirects_and_secret_redaction() {
        assert_eq!(
            encode_form(&[("a[0]".into(), "こんにちは world".into())]),
            "a%5B0%5D=%E3%81%93%E3%82%93%E3%81%AB%E3%81%A1%E3%81%AF%20world"
        );
        let raw = b"manaba \x00\xff test!";
        assert_eq!(base64_decode(&base64_encode(raw)).unwrap(), raw);
        assert_eq!(base64_decode("  aGVs\nbG8= ").unwrap(), b"hello");
        assert!(base64_decode("abc").is_err());

        let files = [MultipartFile {
            field_name: "File".into(),
            filename: "rep\"1.txt".into(),
            content_type: "text/plain".into(),
            data: b"body".to_vec(),
        }];
        let mp = build_multipart("BND", &[("ReportText".into(), "本文".into())], &files);
        let mp_str = String::from_utf8_lossy(&mp);
        assert!(mp_str.contains("--BND\r\n"));
        assert!(mp_str.contains("filename=\"rep1.txt\""));
        assert!(mp_str.contains("本文"));
        assert!(mp_str.contains("--BND--\r\n"));

        // CookieJar
        let mut jar = CookieJar::from_raw_header("sessionid=abc; theme=light");
        jar.update_from_headers(&[
            (
                "Set-Cookie".into(),
                "sessionid=xyz; Path=/; HttpOnly".into(),
            ),
            ("set-cookie".into(), "theme=; Max-Age=0".into()),
        ]);
        assert_eq!(jar.cookie_header().as_deref(), Some("sessionid=xyz"));

        // Base URL & ct_path & ID validation
        for bad in [
            "http://manaba.example.edu",
            "https://user:pw@manaba.example.edu",
            "https://manaba.example.edu?a=1",
            "https://manaba.example.edu#frag",
            "https://manaba.example.edu /bad",
        ] {
            assert!(
                ManabaConfig {
                    base_url: bad.into(),
                    ct_path: None
                }
                .normalized_base_url()
                .is_err()
            );
        }
        assert_eq!(validate_ct_path(None).unwrap(), "ct");
        assert_eq!(validate_ct_path(Some("/custom/ct/")).unwrap(), "custom/ct");
        assert!(validate_ct_path(Some("../etc")).is_err());
        assert!(validate_ct_path(Some("https://evil")).is_err());
        assert!(validate_id("12345", "course_id").is_ok());
        assert!(validate_id("123/../4", "course_id").is_err());

        // Same-host redirect allowed, cross-host blocked without leaking cookies
        assert_eq!(
            resolve_same_host_url(&cfg(), "https://manaba.example.edu/ct/home", "course_101")
                .unwrap(),
            "https://manaba.example.edu/ct/course_101"
        );
        assert!(
            resolve_same_host_url(
                &cfg(),
                "https://manaba.example.edu/ct/home",
                "https://evil.example/steal"
            )
            .is_err()
        );

        let cross_http = MockHttp::new(|_, url, _, _| {
            if url.contains("manaba.example.edu") {
                Ok(redirect_resp(302, "https://other.example/collect", &[]))
            } else {
                panic!("must NEVER follow redirect to another host!");
            }
        });
        let creds = ManabaCredentials {
            session_cookie: Some("sessionid=SUPER_SECRET_CK".into()),
            username: Some("myuser".into()),
            password: Some("SUPER_SECRET_PW".into()),
        };
        let err = dispatch_tool_with_recovery("get_user_info", "{}", &cfg(), &creds, &cross_http)
            .unwrap_err();
        assert!(format!("{err:?}").contains("different host"));
        assert_eq!(cross_http.calls.borrow().len(), 1);

        // Redirect limit (max 5 hops)
        let loop_http = MockHttp::new(|_, _, _, _| Ok(redirect_resp(302, "/ct/home", &[])));
        let err = dispatch_tool_with_recovery("get_user_info", "{}", &cfg(), &creds, &loop_http)
            .unwrap_err();
        assert!(format!("{err:?}").contains("redirect limit"));
        assert_eq!(loop_http.calls.borrow().len(), 6);

        // Transport error secret redaction
        let leak_http =
            MockHttp::new(|_, _, _, _| Err("boom SUPER_SECRET_CK myuser SUPER_SECRET_PW".into()));
        let err = dispatch_tool_with_recovery("get_user_info", "{}", &cfg(), &creds, &leak_http)
            .unwrap_err();
        let msg = format!("{err:?}");
        assert!(!msg.contains("SUPER_SECRET_CK"));
        assert!(!msg.contains("myuser"));
        assert!(!msg.contains("SUPER_SECRET_PW"));
        assert!(msg.contains("[REDACTED]"));
    }

    // 4. Auth recovery & strict write-tool pre-dispatch guard
    #[test]
    fn auth_recovery_and_write_pre_dispatch_guard() {
        let stale_ck = "sessionid=STALE_CK_999";
        let fresh_ck = "sessionid=FRESH_CK_888";
        let user = "student01";
        let pass = "SECRET_PW_777";

        let creds = ManabaCredentials {
            session_cookie: Some(stale_ck.into()),
            username: Some(user.into()),
            password: Some(pass.into()),
        };

        // Read tool with expired cookie -> 1 login -> retry succeeds
        let read_http = MockHttp::new(move |method, url, headers, _body| {
            if url.ends_with("/ct/login") && method == "GET" {
                return Ok(html_resp(
                    200,
                    r#"<form action="/ct/login" method="post">
                        <input type="hidden" name="csrf" value="tok123">
                        <input type="text" name="userid">
                        <input type="password" name="password">
                    </form>"#,
                ));
            }
            if url.ends_with("/ct/login") && method == "POST" {
                return Ok(redirect_resp(
                    302,
                    "/ct/home",
                    &["sessionid=FRESH_CK_888; Path=/"],
                ));
            }
            let ck = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v)
                .unwrap_or("");
            if ck == stale_ck {
                Ok(redirect_resp(
                    302,
                    "https://idp.example.edu/idp/profile/SAML2",
                    &[],
                ))
            } else {
                assert_eq!(ck, fresh_ck);
                Ok(html_resp(200, r#"<div id="mylink">再ログイン成功</div>"#))
            }
        });
        let res = dispatch_tool_with_recovery("get_user_info", "{}", &cfg(), &creds, &read_http)
            .expect("read tool should recover after relogin");
        assert!(extract_text(&res).contains("再ログイン成功"));
        assert_eq!(read_http.calls.borrow().len(), 5);

        // Write tool: initial GET returns login form (pre-dispatch) -> recovers & submits once
        let write_pre_http = MockHttp::new(move |method, url, headers, _body| {
            let ck = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v)
                .unwrap_or("");
            if url.ends_with("/ct/login") && method == "GET" {
                return Ok(html_resp(
                    200,
                    r#"<form action="/ct/login" method="post"><input name="userid"><input type="password" name="password"></form>"#,
                ));
            }
            if url.ends_with("/ct/login") && method == "POST" {
                return Ok(redirect_resp(302, "/ct/home", &["sessionid=FRESH_CK_888"]));
            }
            if url.ends_with("/ct/home") {
                return Ok(html_resp(200, "<html>ホーム</html>"));
            }
            if method == "GET" && ck == stale_ck {
                return Ok(html_resp(
                    200,
                    r#"<form><input name="userid"><input type="password" name="password"></form>"#,
                ));
            }
            if method == "GET" {
                assert_eq!(ck, fresh_ck);
                return Ok(html_resp(
                    200,
                    r#"<form action="course_10_report_20" method="post">
                        <input type="hidden" name="token" value="h1">
                        <textarea name="ReportText"></textarea>
                        <input type="submit" name="action_draft" value="下書き保存">
                    </form>"#,
                ));
            }
            assert_eq!(method, "POST");
            assert_eq!(ck, fresh_ck);
            Ok(html_resp(200, "<h1>保存完了</h1>"))
        });
        let ok = dispatch_tool_with_recovery(
            "save_report_draft",
            r#"{"course_id":"10","report_id":"20","text":"草稿"}"#,
            &cfg(),
            &creds,
            &write_pre_http,
        )
        .expect("pre-dispatch expiry should recover for write tool");
        assert!(extract_text(&ok).contains("draft_saved"));

        // Write tool: final POST returns HTTP 500 -> MUST NOT retry (NotAuth)
        let post_count = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let post_count_c = post_count.clone();
        let write_post_err_http = MockHttp::new(move |method, _url, _headers, _body| {
            if method == "GET" {
                Ok(html_resp(
                    200,
                    r#"<form action="course_10_report_20" method="post">
                        <textarea name="ReportText"></textarea>
                        <input type="submit" name="action_submit" value="提出">
                    </form>"#,
                ))
            } else {
                post_count_c.set(post_count_c.get() + 1);
                Ok(html_resp(500, "server error SECRET_PW_777"))
            }
        });
        let err = dispatch_tool_with_recovery(
            "submit_report",
            r#"{"course_id":"10","report_id":"20","text":"本文"}"#,
            &cfg(),
            &creds,
            &write_post_err_http,
        )
        .unwrap_err();
        assert_eq!(post_count.get(), 1);
        assert!(!format!("{err:?}").contains(pass));

        // Direct login helper test
        let login_http = MockHttp::new(|method, url, _headers, body| {
            if method == "GET" {
                assert_eq!(url, "https://manaba.example.edu/ct/login");
                Ok(html_resp(
                    200,
                    r#"<form action="login" method="post">
                        <input type="hidden" name="UIStyle" value="pc">
                        <input type="text" name="userid">
                        <input type="password" name="password">
                    </form>"#,
                ))
            } else {
                let b = String::from_utf8_lossy(body.unwrap());
                assert!(b.contains("UIStyle=pc"));
                assert!(b.contains("userid=u1"));
                assert!(b.contains("password=p1"));
                Ok(HttpResp {
                    status: 200,
                    headers: vec![("set-cookie".into(), "sessionid=direct-ok; Path=/".into())],
                    body: b"<html><div id='mylink'>OK</div></html>".to_vec(),
                })
            }
        });
        let direct_creds = ManabaCredentials {
            session_cookie: None,
            username: Some("u1".into()),
            password: Some("p1".into()),
        };
        assert_eq!(
            login_with_password(&cfg(), &direct_creds, &login_http).unwrap(),
            "sessionid=direct-ok"
        );
        assert_eq!(
            ManabaError::SessionExpired { pre_dispatch: true }.auth_failure_kind(),
            yadori_plugin_sdk::auth::AuthFailureKind::PreDispatchTokenRejected
        );
        assert_eq!(
            ManabaError::Http(500).auth_failure_kind(),
            yadori_plugin_sdk::auth::AuthFailureKind::NotAuth
        );
    }

    // 5. Realistic Japanese HTML parser tests
    #[test]
    fn html_parsers_handle_japanese_manaba_fixtures() {
        assert_eq!(
            html::decode_entities(
                "A &amp; B &lt;C&gt; &quot;D&quot; &#39;E&#39; &apos;F&apos; G&nbsp;H &#12354; &#x3044;"
            ),
            "A & B <C> \"D\" 'E' 'F' G H あ い"
        );
        assert_eq!(
            html::extract_text(
                "<div>こんにちは<script>alert(1<2)</script><style>.a{color:red}</style><p>世界</p></div>"
            ),
            "こんにちは\n世界"
        );

        let courses_html = r#"
            <table class="stdlist courselist">
              <tr><th>コース名</th><th>年度・学期</th><th>曜限</th><th>担当教員</th></tr>
              <tr>
                <td><a href="course_1001">情報科学入門 &amp; 演習</a></td>
                <td>2026年度 秋学期</td>
                <td>月1,2</td>
                <td>山田 太郎</td>
              </tr>
              <tr>
                <td><a href="course_1002">線形代数I</a></td>
                <td>2026年度 春学期</td>
                <td>火3</td>
                <td>佐藤 花子</td>
              </tr>
              <tr><td><a href="course_1001_news_5">無視されるニュース</a></td></tr>
            </table>
        "#;
        let courses = html::parse_courses(courses_html);
        assert_eq!(courses.len(), 2);
        assert_eq!(courses[0].course_id, "1001");
        assert_eq!(courses[0].title, "情報科学入門 & 演習");
        assert_eq!(courses[0].term.as_deref(), Some("2026年度 秋学期"));
        assert_eq!(courses[0].schedule.as_deref(), Some("月1,2"));
        assert_eq!(courses[0].instructor.as_deref(), Some("山田 太郎"));

        let tasks_html = r#"
            <table class="stdlist home_summary_report">
              <tr>
                <td><a href="course_1001_report_555">第1回レポート</a></td>
                <td><a href="course_1001">情報科学入門</a></td>
                <td>未提出</td>
                <td>2026-12-30 23:59</td>
              </tr>
            </table>
        "#;
        let tasks = html::parse_unsubmitted_tasks(tasks_html, "report");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].kind, "report");
        assert_eq!(tasks[0].course_id.as_deref(), Some("1001"));
        assert_eq!(tasks[0].item_id.as_deref(), Some("555"));
        assert_eq!(tasks[0].status.as_deref(), Some("未提出"));
        assert_eq!(tasks[0].deadline.as_deref(), Some("2026-12-30 23:59"));

        let quiz_html = r#"
            <h1>中間小テスト</h1>
            <table><tr><th>状態</th><td>受付中</td></tr><tr><th>受付終了</th><td>2026-12-31 18:00</td></tr></table>
            <form action="course_1001_query_77" method="post">
              <input type="hidden" name="SessionKey" value="sk1">
              <input type="radio" name="Q1" value="A" checked>
              <input type="radio" name="Q1" value="B">
              <select name="Q2"><option value="1">選択肢1</option><option value="2" selected>選択肢2</option></select>
              <textarea name="Q3">初期回答</textarea>
              <input type="submit" name="submit" value="提出">
            </form>
        "#;
        let qd = html::parse_activity_detail(quiz_html, "quiz", "1001", "77");
        assert_eq!(qd.title.as_deref(), Some("中間小テスト"));
        assert_eq!(qd.status.as_deref(), Some("受付中"));
        assert_eq!(qd.questions.len(), 3);
        assert_eq!(qd.questions[0].current_value.as_deref(), Some("A"));
        assert_eq!(qd.questions[2].current_value.as_deref(), Some("2"));

        let thread_html = r#"
            <h1>質問スレッド</h1>
            <div class="msg-box">2026-12-20 10:00<br>第2回の資料について質問です。</div>
            <div class="msg-box">2026-12-20 12:00<br>修正版をアップロードしました。</div>
        "#;
        let td = html::parse_thread_detail(thread_html, "1001", "9");
        assert_eq!(td.posts.len(), 2);

        let grade_html = r#"
            <h1>成績</h1>
            <table class="stdlist">
              <tr><th>項目</th><th>得点</th><th>状態</th><th>日時</th></tr>
              <tr><td>レポート1</td><td>92</td><td>採点済</td><td>2026-11-10 09:00</td></tr>
            </table>
        "#;
        let gs = html::parse_grades(grade_html, "1001");
        assert_eq!(gs.rows.len(), 1);
        assert_eq!(gs.rows[0].title, "レポート1");
        assert_eq!(gs.rows[0].score.as_deref(), Some("92"));

        let report_html = r#"
            <h1>第1回レポート</h1>
            <table><tr><th>状態</th><td>提出済</td></tr></table>
            <form action="course_1001_report_555" method="post" enctype="multipart/form-data">
              <input type="hidden" name="hid" value="v1">
              <input type="file" name="ReportFile">
              <textarea name="ReportText"></textarea>
              <input type="submit" name="action_submit" value="提出">
            </form>
            <form action="course_1001_report_555" method="post">
              <input type="submit" name="action_cancel" value="取り消す">
            </form>
        "#;
        let rd = html::parse_report_detail(report_html, "1001", "555");
        assert!(rd.can_submit);
        assert!(rd.can_cancel);
        assert_eq!(rd.forms.len(), 2);
    }

    // 6. All 27 manaba HTTP tools dispatch verification (method, path, payload, confirm step)
    #[test]
    fn all_27_manaba_http_tools_dispatch_expected_requests() {
        let creds = ManabaCredentials {
            session_cookie: Some("sessionid=tok-abc".into()),
            username: None,
            password: None,
        };

        let http = MockHttp::new(|method, url, headers, body| {
            let ck = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v)
                .unwrap_or("");
            assert_eq!(ck, "sessionid=tok-abc");

            if method == "POST" {
                let body_bytes = body.unwrap_or(&[]);
                let body_str = String::from_utf8_lossy(body_bytes);
                if body_str.contains("confirm_marker") {
                    return Ok(html_resp(
                        200,
                        "<h1>確定完了</h1><p>提出を受け付けました</p>",
                    ));
                }
                if url.contains("report_20")
                    && !body_str.contains("action_draft")
                    && !body_str.contains("action_upload")
                    && !body_str.contains("action_cancel")
                {
                    if body_str.contains("report.txt") {
                        let ct = headers
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                            .map(|(_, v)| *v)
                            .unwrap_or("");
                        assert!(ct.starts_with("multipart/form-data; boundary="));
                        assert!(body_str.contains("name=\"hidden_rep\"\r\n\r\nr1"));
                    } else {
                        assert!(body_str.contains("hidden_rep=r1"));
                    }
                    // Return confirmation step form
                    return Ok(html_resp(
                        200,
                        r#"<form action="course_10_report_20" method="post">
                            <input type="hidden" name="confirm_marker" value="yes">
                            <input type="submit" name="action_confirm" value="提出を確定">
                        </form>"#,
                    ));
                }
                if url.contains("query_30") && body_str.contains("ans1=B") {
                    return Ok(html_resp(
                        200,
                        r#"<form action="course_10_query_30" method="post">
                            <input type="hidden" name="confirm_marker" value="yes">
                            <input type="submit" name="action_confirm" value="確定">
                        </form>"#,
                    ));
                }
                if url.contains("survey_40") && body_str.contains("s1=yes") {
                    return Ok(html_resp(
                        200,
                        r#"<form action="course_10_survey_40" method="post">
                            <input type="hidden" name="confirm_marker" value="yes">
                            <input type="submit" name="action_confirm" value="確定">
                        </form>"#,
                    ));
                }
                if url.contains("report_20") && body_str.contains("action_cancel") {
                    return Ok(html_resp(
                        200,
                        r#"<form action="course_10_report_20" method="post">
                            <input type="hidden" name="confirm_marker" value="yes">
                            <input type="submit" name="action_confirm" value="取り消し確定">
                        </form>"#,
                    ));
                }
                return Ok(html_resp(200, "<h1>完了</h1><p>処理されました</p>"));
            }

            let html_body = if url.ends_with("/ct/home") {
                r#"<div id="mylink">テスト学生</div>"#
            } else if url.contains("/ct/home_course") {
                r#"<table><tr><td><a href="course_10">情報学</a></td><td>2026秋</td><td>月1</td><td>先生</td></tr></table>"#
            } else if url.contains("/ct/home_summary_report") {
                r#"<table class="home_summary_report"><tr><td><a href="course_10_report_20">R1</a></td><td>未提出</td><td>2026-12-30 23:59</td></tr></table>"#
            } else if url.contains("/ct/home_summary_query") {
                r#"<table class="home_summary_query"><tr><td><a href="course_10_query_30">Q1</a></td><td>未提出</td></tr></table>"#
            } else if url.contains("/ct/home_summary_survey") {
                r#"<table class="home_summary_survey"><tr><td><a href="course_10_survey_40">S1</a></td><td>未提出</td></tr></table>"#
            } else if url.ends_with("/ct/course_10") {
                r#"<h1>情報学</h1><a href="course_10_news_5">休講</a><a href="course_10_report_20">R1</a>"#
            } else if url.ends_with("/ct/course_10_news") {
                r#"<table><tr><td><a href="course_10_news_5">休講</a></td><td>2026-12-01 10:00</td></tr></table>"#
            } else if url.ends_with("/ct/course_10_news_5") {
                r#"<h1>休講</h1><div class="articletext">本日は休講です。</div>"#
            } else if url.ends_with("/ct/course_10_page") {
                r#"<table><tr><td><a href="course_10_page_6">第1回資料</a></td></tr></table>"#
            } else if url.ends_with("/ct/course_10_page_6") {
                r#"<h1>第1回資料</h1><div class="articletext">資料本文</div>"#
            } else if url.ends_with("/ct/course_10_report") {
                r#"<table><tr><td><a href="course_10_report_20">レポート1</a></td><td>受付中</td></tr></table>"#
            } else if url.ends_with("/ct/course_10_report_20") {
                r#"<h1>レポート1</h1>
                   <form action="course_10_report_20" method="post" enctype="multipart/form-data">
                     <input type="hidden" name="hidden_rep" value="r1">
                     <input type="file" name="ReportFile">
                     <textarea name="ReportText"></textarea>
                     <input type="submit" name="action_draft" value="下書き保存">
                     <input type="submit" name="action_upload" value="アップロード">
                     <input type="submit" name="action_submit" value="提出">
                   </form>
                   <form action="course_10_report_20" method="post">
                     <input type="hidden" name="hidden_cancel" value="c1">
                     <input type="submit" name="action_cancel" value="取り消す">
                   </form>"#
            } else if url.ends_with("/ct/course_10_query") {
                r#"<table><tr><td><a href="course_10_query_30">小テスト1</a></td></tr></table>"#
            } else if url.ends_with("/ct/course_10_query_30") {
                r#"<h1>小テスト1</h1>
                   <form action="course_10_query_30" method="post">
                     <input type="hidden" name="hidden_q" value="q1">
                     <input type="radio" name="ans1" value="A">
                     <input type="radio" name="ans1" value="B">
                     <input type="submit" name="action_start" value="開始">
                     <input type="submit" name="action_submit" value="提出">
                   </form>"#
            } else if url.ends_with("/ct/course_10_survey") {
                r#"<table><tr><td><a href="course_10_survey_40">アンケート1</a></td></tr></table>"#
            } else if url.ends_with("/ct/course_10_survey_40") {
                r#"<h1>アンケート1</h1>
                   <form action="course_10_survey_40" method="post">
                     <input type="hidden" name="hidden_s" value="s1">
                     <input type="radio" name="s1" value="yes">
                     <input type="submit" name="action_submit" value="提出">
                   </form>"#
            } else if url.ends_with("/ct/course_10_topics") {
                r#"<table><tr><td><a href="course_10_topics_50">質問スレッド</a></td></tr></table>
                   <form action="course_10_topics" method="post">
                     <input type="hidden" name="hidden_t" value="t1">
                     <input type="text" name="Title">
                     <textarea name="Body"></textarea>
                     <input type="submit" name="action_create" value="作成">
                   </form>"#
            } else if url.ends_with("/ct/course_10_topics_50") {
                r#"<h1>質問スレッド</h1><div class="msg-box">本文</div>
                   <form action="course_10_topics_50" method="post">
                     <input type="hidden" name="hidden_r" value="rep1">
                     <textarea name="Body"></textarea>
                     <input type="submit" name="action_reply" value="返信">
                   </form>"#
            } else if url.ends_with("/ct/course_10_grade") {
                r#"<h1>成績</h1><table><tr><td>レポート1</td><td>90</td></tr></table>"#
            } else if url.ends_with("/ct/course_10_attend") {
                r#"<h1>出席</h1>
                   <form action="course_10_attend" method="post">
                     <input type="hidden" name="hidden_a" value="a1">
                     <input type="text" name="Code">
                     <input type="submit" name="action_attend" value="出席登録">
                   </form>"#
            } else {
                return Err(format!("unhandled mock URL: {method} {url}"));
            };
            Ok(html_resp(200, html_body))
        });

        let cases = vec![
            ("get_user_info", "{}"),
            ("list_courses", r#"{"year":"2026"}"#),
            ("list_unsubmitted_tasks", r#"{"kind":"all"}"#),
            ("get_course_overview", r#"{"course_id":"10"}"#),
            ("list_news", r#"{"course_id":"10"}"#),
            ("get_news_detail", r#"{"course_id":"10","news_id":"5"}"#),
            ("list_course_contents", r#"{"course_id":"10"}"#),
            ("get_content_page", r#"{"course_id":"10","page_id":"6"}"#),
            ("list_reports", r#"{"course_id":"10"}"#),
            (
                "get_report_detail",
                r#"{"course_id":"10","report_id":"20"}"#,
            ),
            ("list_quizzes", r#"{"course_id":"10"}"#),
            ("get_quiz_detail", r#"{"course_id":"10","quiz_id":"30"}"#),
            ("list_surveys", r#"{"course_id":"10"}"#),
            (
                "get_survey_detail",
                r#"{"course_id":"10","survey_id":"40"}"#,
            ),
            ("list_threads", r#"{"course_id":"10"}"#),
            (
                "get_thread_detail",
                r#"{"course_id":"10","thread_id":"50"}"#,
            ),
            ("get_grades", r#"{"course_id":"10"}"#),
            (
                "save_report_draft",
                r#"{"course_id":"10","report_id":"20","text":"草稿"}"#,
            ),
            (
                "submit_report",
                r#"{"course_id":"10","report_id":"20","text":"提出本文","filename":"report.txt","filecontent_base64":"aGVsbG8=","confirm":true}"#,
            ),
            (
                "upload_report_file",
                r#"{"course_id":"10","report_id":"20","filename":"att.txt","filecontent_base64":"aGVsbG8="}"#,
            ),
            (
                "cancel_report_submission",
                r#"{"course_id":"10","report_id":"20"}"#,
            ),
            ("start_quiz", r#"{"course_id":"10","quiz_id":"30"}"#),
            (
                "submit_quiz",
                r#"{"course_id":"10","quiz_id":"30","answers":[{"name":"ans1","value":"B"}],"confirm":true}"#,
            ),
            (
                "submit_survey",
                r#"{"course_id":"10","survey_id":"40","answers":[{"name":"s1","value":"yes"}],"confirm":true}"#,
            ),
            (
                "create_thread",
                r#"{"course_id":"10","title":"新スレ","body":"内容"}"#,
            ),
            (
                "reply_thread",
                r#"{"course_id":"10","thread_id":"50","body":"返信内容"}"#,
            ),
            ("submit_attendance", r#"{"course_id":"10","code":"1234"}"#),
        ];
        assert_eq!(cases.len(), 27);

        for (tool, args) in cases {
            let res = dispatch_tool_with_recovery(tool, args, &cfg(), &creds, &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error);
            if matches!(
                tool,
                "submit_report" | "submit_quiz" | "submit_survey" | "cancel_report_submission"
            ) {
                let v: Value = serde_json::from_str(extract_text(&res)).unwrap();
                assert_eq!(v["confirmed"], true, "expected confirm step for {tool}");
            }
        }

        // Verify URLs, multipart headers, and payloads across recorded HTTP calls
        let calls = http.calls.borrow();
        assert!(
            calls
                .iter()
                .all(|c| c.url.starts_with("https://manaba.example.edu/ct/"))
        );
        let multipart_posts = calls
            .iter()
            .filter(|c| {
                c.method == "POST"
                    && find_header(c, "content-type")
                        .is_some_and(|ct| ct.starts_with("multipart/form-data;"))
            })
            .count();
        assert_eq!(multipart_posts, 2);
        assert!(
            calls
                .iter()
                .any(|c| String::from_utf8_lossy(&c.body).contains("filename=\"report.txt\""))
        );
        assert!(
            calls
                .iter()
                .any(|c| String::from_utf8_lossy(&c.body).contains("filename=\"att.txt\""))
        );
        assert!(
            calls
                .iter()
                .any(|c| String::from_utf8_lossy(&c.body).contains("Code=1234"))
        );
        assert_eq!(
            calls
                .iter()
                .filter(|c| String::from_utf8_lossy(&c.body).contains("confirm_marker=yes"))
                .count(),
            4
        );
    }
}
