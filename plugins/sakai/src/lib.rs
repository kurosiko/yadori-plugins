pub mod sakai;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiHttpClient;

#[cfg(target_arch = "wasm32")]
impl sakai::HttpClient for WasiHttpClient {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<sakai::HttpResp, String> {
        let resp = yadori_plugin_sdk::http::request(method, url, headers, body)?;
        Ok(sakai::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: sakai::SiteSlot) -> sakai::SakaiCredentials {
    let (cookie_key, user_key, pass_key) = slot.secret_keys();
    sakai::SakaiCredentials {
        session_cookie: yadori_plugin_sdk::secrets::get(cookie_key),
        username: yadori_plugin_sdk::secrets::get(user_key),
        password: yadori_plugin_sdk::secrets::get(pass_key),
    }
}

pub struct SakaiPlugin;

impl ToolHandler for SakaiPlugin {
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
            let config: sakai::SakaiMultiConfig = serde_json::from_str(&raw_cfg).map_err(|_| {
                ToolError::NotConfigured(
                    "configure at least one Sakai site base_url in plugin configuration".into(),
                )
            })?;
            let http = WasiHttpClient;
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
                "host stub: use sakai::tools::dispatch_multi_site_tool in native unit tests".into(),
            ))
        }
    }
}

export_plugin!(SakaiPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};
    use yadori_plugin_sdk::Content;

    use super::sakai::{
        CookieJar, HttpClient, HttpResp, SakaiConfig, SakaiCredentials, SakaiError,
        SakaiMultiConfig, SiteEntryConfig, SiteSlot, build_multipart_form_data, build_query,
        decode_base64, encode_form, encode_path_segment, login_session, request_json,
    };
    use super::tools::{
        dispatch_multi_site_tool, dispatch_tool, dispatch_tool_with_recovery, list_tools,
    };

    #[derive(Debug, Clone)]
    struct RecordedCall {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    }

    impl RecordedCall {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }

        fn body_str(&self) -> &str {
            self.body
                .as_deref()
                .map(|b| std::str::from_utf8(b).expect("utf-8 body"))
                .unwrap_or("")
        }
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
                    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                    .collect(),
                body: body.map(<[u8]>::to_vec),
            });
            (self.responder)(method, url, headers, body)
        }
    }

    fn json_resp(status: u16, value: Value) -> HttpResp {
        HttpResp {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }

    fn cfg() -> SakaiConfig {
        SakaiConfig {
            base_url: "https://panda.example.ac.jp/".into(),
        }
    }

    fn cookie_creds(cookie: &str) -> SakaiCredentials {
        SakaiCredentials {
            session_cookie: Some(cookie.into()),
            username: None,
            password: None,
        }
    }

    fn extract_text(res: &yadori_plugin_sdk::CallResult) -> &str {
        match &res.content[0] {
            Content::Text(s) => s,
            _ => panic!("expected text result"),
        }
    }

    #[test]
    fn manifest_matches_runtime_tools_secrets_limits_and_policies() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        assert_eq!(manifest["schema_version"], 1);
        assert_eq!(manifest["id"], "sakai");
        assert_eq!(manifest["name"], "Sakai (PandA / Hoppii)");
        assert_eq!(manifest["version"], "0.1.0");
        assert_eq!(manifest["permissions"]["notifications"], false);
        assert_eq!(manifest["permissions"]["storage"]["kind"], "private");
        assert_eq!(manifest["permissions"]["storage"]["quota_mb"], 10);
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);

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
            let full_name = format!("sakai__{}", tool.name);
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

        // Verify manifest annotations and default_policy match runtime annotations.
        for mt in manifest_tools {
            let name = mt["name"].as_str().unwrap();
            let rt = runtime_tools.iter().find(|t| t.name == name).unwrap();
            let ann = &mt["annotations"];
            assert_eq!(ann["readOnlyHint"], rt.annotations.read_only);
            assert_eq!(ann["destructiveHint"], rt.annotations.destructive);
            assert_eq!(ann["idempotentHint"], rt.annotations.idempotent);
            assert_eq!(ann["openWorldHint"], rt.annotations.open_world);
            let expected_policy = if rt.annotations.read_only {
                "allow"
            } else {
                "ask"
            };
            assert_eq!(mt["default_policy"], expected_policy);
        }

        // Verify config_schema depth <= 1 and no arrays.
        let props = manifest["config_schema"]["properties"].as_object().unwrap();
        assert_eq!(props["base_url"]["format"], "uri");
        for (k, v) in props {
            assert_ne!(v["type"], "array", "config_schema property {k} is an array");
            if v["type"] == "object" {
                for (sk, sv) in v["properties"].as_object().unwrap() {
                    assert_ne!(sv["type"], "object", "{k}.{sk} exceeds depth 1");
                    assert_ne!(sv["type"], "array", "{k}.{sk} is an array");
                }
            }
        }

        // All 12 slot-scoped secrets must be declared and optional.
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
    }

    #[test]
    fn multi_site_routing_list_sites_and_slot_secret_isolation() {
        let multi = SakaiMultiConfig {
            default_site: Some("hoppii".into()),
            site_label: Some("panda".into()),
            base_url: Some("https://panda.example.ac.jp/".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("hoppii".into()),
                base_url: "https://hoppii.example.ac.jp/sakai".into(),
            }),
            site_3: None,
            site_4: None,
        };

        let cookie_a = "JSESSIONID=SECRET_COOKIE_A_111";
        let cookie_b = "JSESSIONID=SECRET_COOKIE_B_222";
        let pass_b = "SECRET_PASS_B_333";

        let creds_map = BTreeMap::from([
            (SiteSlot::Primary, cookie_creds(cookie_a)),
            (
                SiteSlot::Site2,
                SakaiCredentials {
                    session_cookie: Some(cookie_b.into()),
                    username: Some("student-b".into()),
                    password: Some(pass_b.into()),
                },
            ),
        ]);
        let accessed_slots = RefCell::new(Vec::new());
        let creds_for = |slot: SiteSlot| {
            accessed_slots.borrow_mut().push(slot);
            creds_map.get(&slot).cloned().unwrap_or_default()
        };

        let http = MockHttp::new(move |_method, url, headers, _body| {
            let cookie = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v)
                .unwrap_or("");
            if url.starts_with("https://panda.example.ac.jp/") {
                assert_eq!(cookie, cookie_a);
                Ok(json_resp(200, json!({ "site": "panda" })))
            } else if url.starts_with("https://hoppii.example.ac.jp/sakai/") {
                assert_eq!(cookie, cookie_b);
                Ok(json_resp(200, json!({ "site": "hoppii" })))
            } else {
                Err(format!("unexpected url: {url}"))
            }
        });

        // list_sites performs 0 HTTP calls and leaks no secrets or URL paths.
        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let listed_text = extract_text(&listed);
        assert!(!listed_text.contains("SECRET_COOKIE_A_111"));
        assert!(!listed_text.contains("SECRET_COOKIE_B_222"));
        assert!(!listed_text.contains(pass_b));
        assert!(!listed_text.contains("/sakai"));
        let listed_json: Value = serde_json::from_str(listed_text).unwrap();
        assert_eq!(listed_json["default_site"], "hoppii");
        assert_eq!(listed_json["sites"][0]["slot"], "primary");
        assert_eq!(listed_json["sites"][0]["alias"], "panda");
        assert_eq!(listed_json["sites"][0]["host"], "panda.example.ac.jp");
        assert_eq!(listed_json["sites"][0]["auth_mode"], "cookie");
        assert_eq!(listed_json["sites"][0]["is_default"], false);
        assert_eq!(listed_json["sites"][1]["slot"], "site_2");
        assert_eq!(listed_json["sites"][1]["alias"], "hoppii");
        assert_eq!(listed_json["sites"][1]["host"], "hoppii.example.ac.jp");
        assert_eq!(listed_json["sites"][1]["auth_mode"], "cookie+password");
        assert_eq!(listed_json["sites"][1]["is_default"], true);
        assert_eq!(http.calls.borrow().len(), 0);

        // Default site routes to site_2 and loads ONLY site_2 secrets.
        accessed_slots.borrow_mut().clear();
        let res_def =
            dispatch_multi_site_tool("get_session_info", "{}", &multi, creds_for, &http).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_def)).unwrap()["site"],
            "hoppii"
        );
        assert_eq!(*accessed_slots.borrow(), vec![SiteSlot::Site2]);

        // Case-insensitive alias routes to primary and loads ONLY primary secrets.
        accessed_slots.borrow_mut().clear();
        let res_a = dispatch_multi_site_tool(
            "get_session_info",
            r#"{"site":"PANDA"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_a)).unwrap()["site"],
            "panda"
        );
        assert_eq!(*accessed_slots.borrow(), vec![SiteSlot::Primary]);

        // site_1 synonym routes to primary.
        accessed_slots.borrow_mut().clear();
        let res_s1 = dispatch_multi_site_tool(
            "get_session_info",
            r#"{"site":"site_1"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_s1)).unwrap()["site"],
            "panda"
        );
        assert_eq!(*accessed_slots.borrow(), vec![SiteSlot::Primary]);

        // Unknown site fails before loading secrets or making HTTP calls, without URL/secret leak.
        accessed_slots.borrow_mut().clear();
        let err = dispatch_multi_site_tool(
            "get_session_info",
            r#"{"site":"unknown-lms"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap_err();
        let err_msg = format!("{err:?}");
        assert!(err_msg.contains("panda"));
        assert!(err_msg.contains("hoppii"));
        assert!(!err_msg.contains("panda.example.ac.jp"));
        assert!(!err_msg.contains("SECRET_COOKIE_A_111"));
        assert!(accessed_slots.borrow().is_empty());
        assert_eq!(http.calls.borrow().len(), 3);
    }

    #[test]
    fn duplicate_and_reserved_site_aliases_are_rejected() {
        let dup = SakaiMultiConfig {
            site_label: Some("panda".into()),
            base_url: Some("https://panda.example.ac.jp".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("PANDA".into()),
                base_url: "https://hoppii.example.ac.jp".into(),
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = SakaiMultiConfig {
            base_url: Some("https://panda.example.ac.jp".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                base_url: "https://hoppii.example.ac.jp".into(),
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());

        let empty = SakaiMultiConfig::default();
        assert!(matches!(
            empty.configured_sites(),
            Err(SakaiError::NotConfigured(_))
        ));
    }

    #[test]
    fn url_validation_utilities_and_secret_redaction() {
        for bad in [
            "http://panda.example.ac.jp",
            "https://user:pass@panda.example.ac.jp",
            "https://panda.example.ac.jp?x=1",
            "https://panda.example.ac.jp#frag",
            "https://panda.example.ac.jp /path",
            "https://",
        ] {
            assert!(
                SakaiConfig {
                    base_url: bad.into()
                }
                .normalized_base_url()
                .is_err(),
                "expected error for {bad}"
            );
        }
        assert_eq!(
            cfg().normalized_base_url().unwrap(),
            "https://panda.example.ac.jp"
        );
        assert_eq!(cfg().host().unwrap(), "panda.example.ac.jp");

        assert_eq!(
            encode_path_segment("2026 CS/101?a=b"),
            "2026%20CS%2F101%3Fa%3Db"
        );
        assert_eq!(
            encode_form(&[("k 1".into(), "a+b&c".into())]),
            "k%201=a%2Bb%26c"
        );
        assert_eq!(
            build_query(&[("_limit".into(), "10".into()), ("n".into(), "5".into())]),
            "?_limit=10&n=5"
        );
        assert_eq!(build_query(&[]), "");
        assert_eq!(decode_base64("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert!(decode_base64("not!valid").is_err());

        // CookieJar parsing and redaction of ALL slot secrets + active cookie/session id.
        let mut jar =
            CookieJar::from_cookie_header("Cookie: JSESSIONID=abc123.node1; route=r1").unwrap();
        assert_eq!(jar.get("JSESSIONID"), Some("abc123.node1"));
        assert_eq!(jar.get("route"), Some("r1"));
        jar.apply_set_cookie("JSESSIONID=xyz789.node2; Path=/; HttpOnly; Secure");
        jar.apply_set_cookie("route=deleted; Max-Age=0; Path=/");
        assert_eq!(jar.to_header_value(), "JSESSIONID=xyz789.node2");

        let creds = SakaiCredentials {
            session_cookie: Some("JSESSIONID=OLD_SESS_VAL; route=OLD_ROUTE".into()),
            username: Some("SECRET_USER_99".into()),
            password: Some("SECRET_PASS_88".into()),
        };
        let active = "JSESSIONID=ACTIVE_SESS_77";
        let http = MockHttp::new(|_, _, _, _| {
            Err(
                "failed with OLD_SESS_VAL OLD_ROUTE SECRET_USER_99 SECRET_PASS_88 ACTIVE_SESS_77"
                    .into(),
            )
        });
        let err = request_json(
            &cfg(),
            &creds,
            active,
            "GET",
            "/direct/session/current.json",
            &[],
            None,
            None,
            &http,
        )
        .unwrap_err();
        let msg = err.to_string();
        for secret in [
            "OLD_SESS_VAL",
            "OLD_ROUTE",
            "SECRET_USER_99",
            "SECRET_PASS_88",
            "ACTIVE_SESS_77",
        ] {
            assert!(!msg.contains(secret), "secret leaked in: {msg}");
        }

        // Multipart boundary avoids collision with payload bytes.
        let (ct, body) = build_multipart_form_data(
            &[("siteId", "s1")],
            Some(super::sakai::MultipartFile {
                field_name: "file",
                filename: "a\"b\r\n.txt",
                content_type: "text/plain",
                data: b"----YadoriSakaiBoundary7MA4YWxkTrZu0gW payload",
            }),
        );
        assert!(
            ct.starts_with("multipart/form-data; boundary=----YadoriSakaiBoundary7MA4YWxkTrZu0gW1")
        );
        let body_str = String::from_utf8_lossy(&body);
        assert!(body_str.contains("filename=\"ab.txt\""));
    }

    #[test]
    fn direct_session_login_supports_set_cookie_and_plain_body() {
        let creds = SakaiCredentials {
            session_cookie: None,
            username: Some("alice".into()),
            password: Some("secret-pw".into()),
        };

        let cookie_http = MockHttp::new(|method, url, headers, body| {
            assert_eq!(method, "POST");
            assert_eq!(url, "https://panda.example.ac.jp/direct/session");
            let ct = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                .map(|(_, v)| *v);
            assert_eq!(ct, Some("application/x-www-form-urlencoded"));
            assert_eq!(
                std::str::from_utf8(body.unwrap()).unwrap(),
                "_username=alice&_password=secret-pw"
            );
            Ok(HttpResp {
                status: 201,
                headers: vec![
                    (
                        "Set-Cookie".into(),
                        "JSESSIONID=sess-from-hdr.node1; Path=/; HttpOnly; Secure".into(),
                    ),
                    ("Set-Cookie".into(), "SERVERID=s01; Path=/".into()),
                ],
                body: b"ignored".to_vec(),
            })
        });
        assert_eq!(
            login_session(&cfg(), &creds, &cookie_http).unwrap(),
            "JSESSIONID=sess-from-hdr.node1; SERVERID=s01"
        );

        let body_http = MockHttp::new(|_, _, _, _| {
            Ok(HttpResp {
                status: 201,
                headers: vec![],
                body: b"  plain-session-id-456\n".to_vec(),
            })
        });
        assert_eq!(
            login_session(&cfg(), &creds, &body_http).unwrap(),
            "JSESSIONID=plain-session-id-456"
        );
    }

    #[test]
    fn expired_cookie_recovers_once_for_read_and_pre_dispatch_write_only() {
        let stale = "JSESSIONID=STALE_COOKIE_1";
        let fresh = "JSESSIONID=FRESH_COOKIE_2";
        let pass = "SECRET_LOGIN_PW";
        let creds = SakaiCredentials {
            session_cookie: Some(stale.into()),
            username: Some("student".into()),
            password: Some(pass.into()),
        };

        // Read recovers on 401 -> 1 relogin -> 1 retry.
        let read_http = MockHttp::new(move |method, url, headers, _| {
            if method == "POST" && url.ends_with("/direct/session") {
                return Ok(HttpResp {
                    status: 201,
                    headers: vec![("Set-Cookie".into(), format!("{fresh}; Path=/"))],
                    body: Vec::new(),
                });
            }
            let cookie = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v);
            if cookie == Some(stale) {
                Ok(HttpResp {
                    status: 401,
                    headers: vec![],
                    body: b"unauthorized".to_vec(),
                })
            } else {
                assert_eq!(cookie, Some(fresh));
                Ok(json_resp(200, json!({ "userEid": "student" })))
            }
        });
        let ok = dispatch_tool_with_recovery("get_session_info", "{}", &cfg(), &creds, &read_http)
            .expect("401 should trigger relogin + retry");
        assert!(!ok.is_error);
        assert_eq!(read_http.calls.borrow().len(), 3);

        // Write recovers on pre-dispatch 403 -> 1 relogin -> 1 retry.
        let write_auth_http = MockHttp::new(move |method, url, headers, _| {
            if method == "POST" && url.ends_with("/direct/session") {
                return Ok(HttpResp {
                    status: 201,
                    headers: vec![],
                    body: b"FRESH_COOKIE_2".to_vec(),
                });
            }
            let cookie = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| *v);
            if cookie == Some(stale) {
                Ok(HttpResp {
                    status: 403,
                    headers: vec![],
                    body: b"forbidden".to_vec(),
                })
            } else {
                assert_eq!(cookie, Some(fresh));
                Ok(json_resp(201, json!({ "submitted": true })))
            }
        });
        let write_ok = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"assignment_id":"a-1","submitted_text":"final"}"#,
            &cfg(),
            &creds,
            &write_auth_http,
        )
        .expect("403 pre-dispatch should recover for write tool");
        assert!(!write_ok.is_error);
        assert_eq!(write_auth_http.calls.borrow().len(), 3);

        // Non-auth error (500) MUST NOT retry a write tool.
        let write_500_http = MockHttp::new(|_, _, _, _| {
            Ok(HttpResp {
                status: 500,
                headers: vec![],
                body: b"internal server error".to_vec(),
            })
        });
        let err = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"assignment_id":"a-1"}"#,
            &cfg(),
            &creds,
            &write_500_http,
        )
        .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(!err_str.contains("STALE_COOKIE_1"));
        assert!(!err_str.contains(pass));
        assert_eq!(write_500_http.calls.borrow().len(), 1);
    }

    #[test]
    fn all_23_sakai_http_tools_dispatch_expected_requests() {
        let cookie = "JSESSIONID=TOK_ALL_23; route=r9";
        let creds = cookie_creds(cookie);
        let http = MockHttp::new(|_, _, _, _| Ok(json_resp(200, json!({ "ok": true }))));

        let cases: Vec<(&str, &str, &str, &str)> = vec![
            (
                "get_session_info",
                "{}",
                "GET",
                "https://panda.example.ac.jp/direct/session/current.json",
            ),
            (
                "list_courses",
                r#"{"limit":20,"start":5}"#,
                "GET",
                "https://panda.example.ac.jp/direct/site.json?_limit=20&_start=5",
            ),
            (
                "get_course_detail",
                r#"{"site_id":"2026 CS/1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/site/2026%20CS%2F1.json",
            ),
            (
                "list_announcements",
                r#"{"limit":10,"days":7}"#,
                "GET",
                "https://panda.example.ac.jp/direct/announcement/user.json?n=10&d=7",
            ),
            (
                "list_announcements",
                r#"{"site_id":"s1","limit":5}"#,
                "GET",
                "https://panda.example.ac.jp/direct/announcement/site/s1.json?n=5",
            ),
            (
                "list_assignments",
                "{}",
                "GET",
                "https://panda.example.ac.jp/direct/assignment/my.json",
            ),
            (
                "list_assignments",
                r#"{"site_id":"s1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/assignment/site/s1.json",
            ),
            (
                "get_assignment_detail",
                r#"{"assignment_id":"a/1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/assignment/item/a%2F1.json",
            ),
            (
                "get_assignment_submission",
                r#"{"assignment_id":"a1","user_id":"u1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/assignment/submission/a1.json?userId=u1",
            ),
            (
                "list_resources",
                "{}",
                "GET",
                "https://panda.example.ac.jp/direct/content/my.json",
            ),
            (
                "list_resources",
                r#"{"site_id":"s1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/content/site/s1.json",
            ),
            (
                "get_grades",
                r#"{"site_id":"s1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/gradebook/site/s1.json",
            ),
            (
                "list_quizzes",
                r#"{"site_id":"s1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/sam_pub/context/s1.json",
            ),
            (
                "get_quiz_detail",
                r#"{"quiz_id":"q1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/sam_pub/q1.json",
            ),
            (
                "list_forums",
                r#"{"site_id":"s1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/forums/site/s1.json",
            ),
            (
                "get_forum_topic",
                r#"{"topic_id":"t1","site_id":"s1","forum_id":"f1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/forums/site/s1/forum/f1/topic/t1.json",
            ),
            (
                "list_calendar_events",
                r#"{"first_date":"2026-12-01","last_date":"2026-12-31"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/calendar/my.json?firstDate=2026-12-01&lastDate=2026-12-31",
            ),
            (
                "list_syllabus",
                r#"{"site_id":"s1"}"#,
                "GET",
                "https://panda.example.ac.jp/direct/syllabus/site/s1.json",
            ),
            (
                "save_assignment_draft",
                r#"{"assignment_id":"a1","submitted_text":"draft text","attachments":["/content/f.pdf"]}"#,
                "POST",
                "https://panda.example.ac.jp/direct/assignment/submission",
            ),
            (
                "submit_assignment",
                r#"{"assignment_id":"a1","submission_id":"sub-9","submitted_text":"final","accept_honor_pledge":true}"#,
                "PUT",
                "https://panda.example.ac.jp/direct/assignment/submission/sub-9",
            ),
            (
                "upload_resource",
                r#"{"site_id":"s1","filename":"notes.txt","content_type":"text/plain","content_base64":"aGVsbG8=","path":"/week1","description":"Lecture notes"}"#,
                "POST",
                "https://panda.example.ac.jp/direct/content/new",
            ),
            (
                "post_forum_message",
                r#"{"site_id":"s1","forum_id":"f1","topic_id":"t1","title":"Question","body":"Hello?","reply_to_id":"m0"}"#,
                "POST",
                "https://panda.example.ac.jp/direct/forums/message",
            ),
            (
                "create_announcement",
                r#"{"site_id":"s1","title":"Notice","body":"Exam moved","access":"site"}"#,
                "POST",
                "https://panda.example.ac.jp/direct/announcement/new",
            ),
            (
                "create_calendar_event",
                r#"{"site_id":"s1","title":"Lab","start_time":"2026-12-26T10:00:00Z","duration_minutes":90,"description":"Bring laptop","location":"Room 201","event_type":"Class section - Discussion"}"#,
                "POST",
                "https://panda.example.ac.jp/direct/calendar/new",
            ),
            (
                "create_site_note",
                r#"{"site_id":"s1","title":"Memo","body":"Remember slides"}"#,
                "POST",
                "https://panda.example.ac.jp/direct/site/s1/note",
            ),
            (
                "mark_announcement_read",
                r#"{"announcement_id":"ann-42","site_id":"s1"}"#,
                "POST",
                "https://panda.example.ac.jp/direct/announcement/ann-42/read",
            ),
        ];

        // Confirm every single one of the 23 HTTP tools is covered.
        let covered: BTreeSet<&str> = cases.iter().map(|(name, _, _, _)| *name).collect();
        let expected_http_tools: BTreeSet<&str> = list_tools()
            .into_iter()
            .filter(|t| t.name != "list_sites")
            .map(|t| match t.name.as_str() {
                "get_session_info" => "get_session_info",
                "list_courses" => "list_courses",
                "get_course_detail" => "get_course_detail",
                "list_announcements" => "list_announcements",
                "list_assignments" => "list_assignments",
                "get_assignment_detail" => "get_assignment_detail",
                "get_assignment_submission" => "get_assignment_submission",
                "list_resources" => "list_resources",
                "get_grades" => "get_grades",
                "list_quizzes" => "list_quizzes",
                "get_quiz_detail" => "get_quiz_detail",
                "list_forums" => "list_forums",
                "get_forum_topic" => "get_forum_topic",
                "list_calendar_events" => "list_calendar_events",
                "list_syllabus" => "list_syllabus",
                "save_assignment_draft" => "save_assignment_draft",
                "submit_assignment" => "submit_assignment",
                "upload_resource" => "upload_resource",
                "post_forum_message" => "post_forum_message",
                "create_announcement" => "create_announcement",
                "create_calendar_event" => "create_calendar_event",
                "create_site_note" => "create_site_note",
                "mark_announcement_read" => "mark_announcement_read",
                other => panic!("unexpected tool: {other}"),
            })
            .collect();
        assert_eq!(covered.len(), 23);
        assert_eq!(covered, expected_http_tools);

        for (idx, (tool, args, expected_method, expected_url)) in cases.iter().enumerate() {
            let res = dispatch_tool(tool, args, &cfg(), &creds, cookie, &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error);
            let calls = http.calls.borrow();
            let rec = &calls[idx];
            assert_eq!(rec.method, *expected_method, "method mismatch for {tool}");
            assert_eq!(rec.url, *expected_url, "url mismatch for {tool}");
            assert_eq!(
                rec.header("cookie"),
                Some(cookie),
                "cookie mismatch for {tool}"
            );

            match *tool {
                "save_assignment_draft" => {
                    assert_eq!(rec.header("content-type"), Some("application/json"));
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["assignmentId"], "a1");
                    assert_eq!(body["draft"], true);
                    assert_eq!(body["submittedText"], "draft text");
                    assert_eq!(body["attachments"], json!(["/content/f.pdf"]));
                }
                "submit_assignment" => {
                    assert_eq!(rec.header("content-type"), Some("application/json"));
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["assignmentId"], "a1");
                    assert_eq!(body["draft"], false);
                    assert_eq!(body["status"], "submitted");
                    assert_eq!(body["honorPledge"], true);
                }
                "upload_resource" => {
                    let ct = rec.header("content-type").unwrap();
                    assert!(ct.starts_with("multipart/form-data; boundary="));
                    let body = rec.body_str();
                    assert!(body.contains("name=\"siteId\"\r\n\r\ns1"));
                    assert!(body.contains("name=\"name\"\r\n\r\nnotes.txt"));
                    assert!(body.contains("name=\"path\"\r\n\r\n/week1"));
                    assert!(body.contains("name=\"description\"\r\n\r\nLecture notes"));
                    assert!(body.contains("filename=\"notes.txt\""));
                    assert!(body.contains("Content-Type: text/plain\r\n\r\nhello"));
                }
                "post_forum_message" => {
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["siteId"], "s1");
                    assert_eq!(body["forumId"], "f1");
                    assert_eq!(body["topicId"], "t1");
                    assert_eq!(body["inReplyTo"], "m0");
                }
                "create_announcement" => {
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["title"], "Notice");
                    assert_eq!(body["announcementAccess"], "site");
                }
                "create_calendar_event" => {
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["firstTime"], "2026-12-26T10:00:00Z");
                    assert_eq!(body["duration"], 90);
                    assert_eq!(body["location"], "Room 201");
                }
                "create_site_note" => {
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["siteId"], "s1");
                    assert_eq!(body["title"], "Memo");
                }
                "mark_announcement_read" => {
                    let body: Value = serde_json::from_str(rec.body_str()).unwrap();
                    assert_eq!(body["read"], true);
                    assert_eq!(body["siteId"], "s1");
                }
                _ => {}
            }
        }
    }
}
