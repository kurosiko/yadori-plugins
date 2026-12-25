pub mod blackboard;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiHttpClient;

#[cfg(target_arch = "wasm32")]
impl blackboard::HttpClient for WasiHttpClient {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<blackboard::HttpResp, String> {
        let resp = yadori_plugin_sdk::http::request(method, url, headers, body)?;
        Ok(blackboard::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: blackboard::SiteSlot) -> blackboard::BlackboardCredentials {
    let (access_key, refresh_key, client_id_key, client_secret_key) = slot.secret_keys();
    blackboard::BlackboardCredentials {
        access_token: yadori_plugin_sdk::secrets::get(access_key),
        refresh_token: yadori_plugin_sdk::secrets::get(refresh_key),
        client_id: yadori_plugin_sdk::secrets::get(client_id_key),
        client_secret: yadori_plugin_sdk::secrets::get(client_secret_key),
    }
}

pub struct BlackboardPlugin;

impl ToolHandler for BlackboardPlugin {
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
            let config: blackboard::BlackboardMultiConfig = serde_json::from_str(&raw_cfg)
                .map_err(|_| {
                    ToolError::NotConfigured(
                        "configure at least one Blackboard site base_url in plugin configuration"
                            .into(),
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
                "host stub: use blackboard::tools::dispatch_multi_site_tool in native unit tests"
                    .into(),
            ))
        }
    }
}

export_plugin!(BlackboardPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};
    use yadori_plugin_sdk::Content;

    use super::blackboard::{
        ApiSession, BlackboardConfig, BlackboardCredentials, BlackboardError,
        BlackboardMultiConfig, HttpClient, HttpResp, SiteEntryConfig, SiteSlot,
        acquire_oauth_token, base64_decode, base64_encode, build_query, encode_form,
        encode_path_segment, percent_encode,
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

    type MockResponder = Box<dyn Fn(&RecordedCall) -> Result<HttpResp, String>>;

    struct MockHttp {
        calls: RefCell<Vec<RecordedCall>>,
        responder: MockResponder,
    }

    impl MockHttp {
        fn new<F>(f: F) -> Self
        where
            F: Fn(&RecordedCall) -> Result<HttpResp, String> + 'static,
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
            let call = RecordedCall {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.to_ascii_lowercase(), (*v).to_string()))
                    .collect(),
                body: body.map(<[u8]>::to_vec),
            };
            self.calls.borrow_mut().push(call.clone());
            (self.responder)(&call)
        }
    }

    fn json_resp(status: u16, value: Value) -> Result<HttpResp, String> {
        Ok(HttpResp {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        })
    }

    fn header_value<'a>(call: &'a RecordedCall, name: &str) -> Option<&'a str> {
        call.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn cfg() -> BlackboardConfig {
        BlackboardConfig {
            base_url: "https://bb.example.edu/".into(),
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
        assert_eq!(manifest["id"], "blackboard");
        assert_eq!(manifest["version"], "0.1.0");
        assert_eq!(manifest["permissions"]["notifications"], false);
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);

        let manifest_tools = manifest["tools"].as_array().unwrap();
        let runtime_tools = list_tools();
        assert_eq!(runtime_tools.len(), 26);
        assert_eq!(manifest_tools.len(), 26);

        let manifest_by_name: BTreeMap<&str, &Value> = manifest_tools
            .iter()
            .map(|t| (t["name"].as_str().unwrap(), t))
            .collect();
        let runtime_names: BTreeSet<&str> = runtime_tools.iter().map(|t| t.name.as_str()).collect();
        let manifest_names: BTreeSet<&str> = manifest_by_name.keys().copied().collect();
        assert_eq!(manifest_names, runtime_names);

        let read_count = runtime_tools
            .iter()
            .filter(|t| t.annotations.read_only)
            .count();
        let write_count = runtime_tools
            .iter()
            .filter(|t| !t.annotations.read_only)
            .count();
        assert_eq!(read_count, 17);
        assert_eq!(write_count, 9);

        for tool in &runtime_tools {
            let full_name = format!("blackboard__{}", tool.name);
            assert!(
                full_name.len() <= 64,
                "qualified tool name exceeds 64 chars: {full_name}"
            );

            let m = manifest_by_name[tool.name.as_str()];
            assert_eq!(m["annotations"]["readOnlyHint"], tool.annotations.read_only);
            assert_eq!(
                m["annotations"]["destructiveHint"],
                tool.annotations.destructive
            );
            assert_eq!(
                m["annotations"]["idempotentHint"],
                tool.annotations.idempotent
            );
            assert_eq!(
                m["annotations"]["openWorldHint"],
                tool.annotations.open_world
            );
            let expected_policy = if tool.annotations.read_only {
                "allow"
            } else {
                "ask"
            };
            assert_eq!(m["default_policy"].as_str().unwrap(), expected_policy);
            assert!(!m["title"].as_str().unwrap().is_empty());

            let schema: Value = serde_json::from_str(&tool.input_schema).unwrap();
            if tool.name == "list_sites" {
                assert!(!tool.annotations.open_world);
            } else {
                assert!(tool.annotations.open_world);
                assert_eq!(schema["properties"]["site"]["type"], "string");
            }
            if tool.name == "create_attempt" {
                assert!(tool.annotations.destructive);
            } else if !tool.annotations.read_only {
                assert!(!tool.annotations.destructive);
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
            let (a, r, cid, csec) = slot.secret_keys();
            assert!(declared_keys.contains(a));
            assert!(declared_keys.contains(r));
            assert!(declared_keys.contains(cid));
            assert!(declared_keys.contains(csec));
        }

        // Verify config_schema stays depth <= 1 and contains no arrays.
        let props = manifest["config_schema"]["properties"].as_object().unwrap();
        for prop in props.values() {
            assert_ne!(prop["type"], "array");
            if prop["type"] == "object" {
                for nested in prop["properties"].as_object().unwrap().values() {
                    assert_ne!(nested["type"], "object");
                    assert_ne!(nested["type"], "array");
                }
            }
        }
    }

    #[test]
    fn multi_site_routing_list_sites_and_secret_isolation() {
        let multi = BlackboardMultiConfig {
            default_site: Some("lab".into()),
            site_label: Some("main-uni".into()),
            base_url: Some("https://bb-a.example.edu/".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("lab".into()),
                base_url: "https://bb-b.example.edu/custom-path".into(),
            }),
            site_3: None,
            site_4: None,
        };

        let tok_a = "BB_TOK_A_SENTINEL";
        let tok_b = "BB_TOK_B_SENTINEL";
        let ref_b = "BB_REF_B_SENTINEL";
        let sec_b = "BB_SEC_B_SENTINEL";

        let creds_map = BTreeMap::from([
            (
                SiteSlot::Primary,
                BlackboardCredentials {
                    access_token: Some(tok_a.into()),
                    ..Default::default()
                },
            ),
            (
                SiteSlot::Site2,
                BlackboardCredentials {
                    access_token: Some(tok_b.into()),
                    refresh_token: Some(ref_b.into()),
                    client_id: Some("cid-b".into()),
                    client_secret: Some(sec_b.into()),
                },
            ),
        ]);
        let creds_for = |slot: SiteSlot| creds_map.get(&slot).cloned().unwrap_or_default();

        let http = MockHttp::new(|call| {
            let auth = header_value(call, "authorization").unwrap_or("");
            if call.url.starts_with("https://bb-a.example.edu/") {
                assert_eq!(auth, "Bearer BB_TOK_A_SENTINEL");
                json_resp(200, json!({ "site": "A" }))
            } else if call
                .url
                .starts_with("https://bb-b.example.edu/custom-path/")
            {
                assert_eq!(auth, "Bearer BB_TOK_B_SENTINEL");
                json_resp(200, json!({ "site": "B" }))
            } else {
                Err(format!("unexpected url: {}", call.url))
            }
        });

        // 1. list_sites performs 0 HTTP calls and never leaks secrets or URL paths.
        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let listed_text = extract_text(&listed);
        assert!(!listed_text.contains(tok_a));
        assert!(!listed_text.contains(tok_b));
        assert!(!listed_text.contains(ref_b));
        assert!(!listed_text.contains(sec_b));
        assert!(!listed_text.contains("/custom-path"));
        let listed_json: Value = serde_json::from_str(listed_text).unwrap();
        assert_eq!(listed_json["default_site"], "lab");
        assert_eq!(listed_json["sites"][0]["slot"], "primary");
        assert_eq!(listed_json["sites"][0]["alias"], "main-uni");
        assert_eq!(listed_json["sites"][0]["host"], "bb-a.example.edu");
        assert_eq!(listed_json["sites"][0]["auth_mode"], "token");
        assert_eq!(listed_json["sites"][0]["is_default"], false);
        assert_eq!(listed_json["sites"][1]["slot"], "site_2");
        assert_eq!(listed_json["sites"][1]["alias"], "lab");
        assert_eq!(listed_json["sites"][1]["host"], "bb-b.example.edu");
        assert_eq!(listed_json["sites"][1]["auth_mode"], "token+refresh");
        assert_eq!(listed_json["sites"][1]["is_default"], true);
        assert_eq!(http.calls.borrow().len(), 0);

        // 2. No `site` arg -> routes to default_site ("lab" = site_2).
        let def_res =
            dispatch_multi_site_tool("get_current_user", "{}", &multi, creds_for, &http).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&def_res)).unwrap()["site"],
            "B"
        );

        // 3. Case-insensitive alias routes to primary.
        let a_res = dispatch_multi_site_tool(
            "get_current_user",
            r#"{"site":"MAIN-UNI"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&a_res)).unwrap()["site"],
            "A"
        );

        // 4. `site_1` synonym routes to primary.
        let s1_res = dispatch_multi_site_tool(
            "get_current_user",
            r#"{"site":"site_1"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&s1_res)).unwrap()["site"],
            "A"
        );

        // 5. Unknown site fails before HTTP without URL or secret leaks.
        let err = dispatch_multi_site_tool(
            "get_current_user",
            r#"{"site":"missing-site"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(err_str.contains("main-uni"));
        assert!(err_str.contains("lab"));
        assert!(!err_str.contains("bb-a.example.edu"));
        assert!(!err_str.contains(tok_a));
        assert!(!err_str.contains(sec_b));
        assert_eq!(http.calls.borrow().len(), 3);

        // 6. Verify creds_for_slot is only queried for resolved slot on tool calls.
        let queried = RefCell::new(Vec::new());
        let tracking_creds = |slot: SiteSlot| {
            queried.borrow_mut().push(slot);
            creds_for(slot)
        };
        dispatch_multi_site_tool(
            "get_current_user",
            r#"{"site":"site_2"}"#,
            &multi,
            tracking_creds,
            &http,
        )
        .unwrap();
        assert_eq!(*queried.borrow(), vec![SiteSlot::Site2]);
    }

    #[test]
    fn duplicate_reserved_and_empty_configs_are_rejected() {
        let dup = BlackboardMultiConfig {
            site_label: Some("uni".into()),
            base_url: Some("https://bb-a.example.edu".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("UNI".into()),
                base_url: "https://bb-b.example.edu".into(),
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = BlackboardMultiConfig {
            base_url: Some("https://bb-a.example.edu".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                base_url: "https://bb-b.example.edu".into(),
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());

        let empty = BlackboardMultiConfig::default();
        assert!(matches!(
            empty.configured_sites(),
            Err(BlackboardError::NotConfigured(_))
        ));
    }

    #[test]
    fn url_validation_encoding_and_secret_redaction() {
        for bad in [
            "http://bb.example.edu",
            "https://user:pass@bb.example.edu",
            "https://bb.example.edu?x=1",
            "https://bb.example.edu#frag",
            "https://bb.example.edu/with space",
            "https://",
        ] {
            assert!(
                BlackboardConfig {
                    base_url: bad.into()
                }
                .normalized_base_url()
                .is_err(),
                "expected error for {bad}"
            );
        }
        assert_eq!(
            cfg().normalized_base_url().unwrap(),
            "https://bb.example.edu"
        );
        assert_eq!(cfg().host().unwrap(), "bb.example.edu");

        assert_eq!(percent_encode("a/b c?d#e"), "a%2Fb%20c%3Fd%23e");
        assert_eq!(
            encode_form(&[("k 1".into(), "v+2/3".into())]),
            "k%201=v%2B2%2F3"
        );
        assert_eq!(
            build_query(&[("limit".into(), "10".into()), ("q".into(), "a b".into())]),
            "?limit=10&q=a%20b"
        );
        assert!(encode_path_segment("..").is_err());
        assert!(encode_path_segment(".").is_err());
        assert!(encode_path_segment("   ").is_err());
        assert_eq!(encode_path_segment("_12/3_1").unwrap(), "_12%2F3_1");

        assert_eq!(base64_encode(b"cid:sec"), "Y2lkOnNlYw==");
        assert_eq!(base64_decode("Y2lkOnNlYw==").unwrap(), b"cid:sec");
        assert_eq!(base64_decode("a GVs\nbG8=").unwrap(), b"hello");
        assert!(base64_decode("abc").is_err());
        assert!(base64_decode("ab=c").is_err());

        let access = "ACCESS_SECRET_AAA";
        let refresh = "REFRESH_SECRET_BBB";
        let client_secret = "CLIENT_SECRET_CCC";
        let active = "ACTIVE_TOK_DDD";
        let creds = BlackboardCredentials {
            access_token: Some(access.into()),
            refresh_token: Some(refresh.into()),
            client_id: Some("cid".into()),
            client_secret: Some(client_secret.into()),
        };
        let config = cfg();
        let err_msg = format!("boom {access} {refresh} {client_secret} {active}");
        let http = MockHttp::new(move |_| Err(err_msg.clone()));
        let session = ApiSession {
            config: &config,
            creds: &creds,
            token: active,
            http: &http,
        };
        let err = session
            .request("GET", "/learn/api/public/v1/users/me", &[], None)
            .unwrap_err();
        let rendered = err.to_string();
        for s in [access, refresh, client_secret, active] {
            assert!(!rendered.contains(s), "leaked secret {s} in: {rendered}");
        }
        assert!(rendered.contains("[REDACTED]"));

        // Ensure acquire_oauth_token also redacts client_secret, refresh_token, and Basic auth.
        let basic_b64 = base64_encode(format!("cid:{client_secret}").as_bytes());
        let oauth_http = MockHttp::new(move |_| {
            Err(format!("oauth fail {refresh} {client_secret} {basic_b64}"))
        });
        let oauth_err = acquire_oauth_token(&cfg(), &creds, &oauth_http).unwrap_err();
        let oauth_rendered = oauth_err.to_string();
        assert!(!oauth_rendered.contains(refresh));
        assert!(!oauth_rendered.contains(client_secret));
        assert!(
            !oauth_rendered.contains(&base64_encode(format!("cid:{client_secret}").as_bytes()))
        );
    }

    #[test]
    fn oauth2_refresh_token_and_client_credentials_recovery() {
        let stale = "STALE_ACCESS_111";
        let fresh_refresh = "FRESH_FROM_REFRESH_222";
        let fresh_cc = "FRESH_FROM_CC_333";
        let refresh_tok = "REFRESH_TOK_444";
        let c_id = "my-client-id";
        let c_sec = "my-client-secret";
        let expected_basic = format!(
            "Basic {}",
            base64_encode(format!("{c_id}:{c_sec}").as_bytes())
        );

        // 1. Read tool with expired access_token + refresh_token -> 401 -> refresh_token grant -> retry once.
        let expected_basic_1 = expected_basic.clone();
        let refresh_http = MockHttp::new(move |call| {
            if call.url == "https://bb.example.edu/learn/api/public/v1/oauth2/token" {
                assert_eq!(call.method, "POST");
                assert_eq!(
                    header_value(call, "authorization"),
                    Some(expected_basic_1.as_str())
                );
                let body = String::from_utf8(call.body.clone().unwrap()).unwrap();
                assert_eq!(
                    body,
                    "grant_type=refresh_token&refresh_token=REFRESH_TOK_444"
                );
                return json_resp(200, json!({ "access_token": fresh_refresh }));
            }
            if header_value(call, "authorization") == Some("Bearer STALE_ACCESS_111") {
                json_resp(401, json!({ "message": "expired" }))
            } else {
                assert_eq!(
                    header_value(call, "authorization"),
                    Some("Bearer FRESH_FROM_REFRESH_222")
                );
                json_resp(200, json!({ "userName": "alice" }))
            }
        });
        let refresh_creds = BlackboardCredentials {
            access_token: Some(stale.into()),
            refresh_token: Some(refresh_tok.into()),
            client_id: Some(c_id.into()),
            client_secret: Some(c_sec.into()),
        };
        let res = dispatch_tool_with_recovery(
            "get_current_user",
            "{}",
            &cfg(),
            &refresh_creds,
            &refresh_http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res)).unwrap()["userName"],
            "alice"
        );
        assert_eq!(refresh_http.calls.borrow().len(), 3);

        // 2. Missing access_token with client_credentials only -> acquires token first, calls API once.
        let expected_basic_2 = expected_basic.clone();
        let cc_http = MockHttp::new(move |call| {
            if call.url == "https://bb.example.edu/learn/api/public/v1/oauth2/token" {
                assert_eq!(
                    header_value(call, "authorization"),
                    Some(expected_basic_2.as_str())
                );
                let body = String::from_utf8(call.body.clone().unwrap()).unwrap();
                assert_eq!(body, "grant_type=client_credentials");
                return json_resp(200, json!({ "access_token": fresh_cc }));
            }
            assert_eq!(
                header_value(call, "authorization"),
                Some("Bearer FRESH_FROM_CC_333")
            );
            json_resp(200, json!({ "id": "_1_1" }))
        });
        let cc_creds = BlackboardCredentials {
            access_token: None,
            refresh_token: None,
            client_id: Some(c_id.into()),
            client_secret: Some(c_sec.into()),
        };
        let cc_res =
            dispatch_tool_with_recovery("get_current_user", "{}", &cfg(), &cc_creds, &cc_http)
                .unwrap();
        assert!(!cc_res.is_error);
        assert_eq!(cc_http.calls.borrow().len(), 2);

        // 3. Write tool retries on HTTP 401 (PreDispatchTokenRejected) using client_credentials.
        let write_401_http = MockHttp::new(move |call| {
            if call.url.ends_with("/oauth2/token") {
                return json_resp(200, json!({ "access_token": fresh_cc }));
            }
            if header_value(call, "authorization") == Some("Bearer STALE_ACCESS_111") {
                json_resp(401, json!({ "message": "unauthorized" }))
            } else {
                json_resp(201, json!({ "id": "_attempt_1" }))
            }
        });
        let write_stale_creds = BlackboardCredentials {
            access_token: Some(stale.into()),
            refresh_token: None,
            client_id: Some(c_id.into()),
            client_secret: Some(c_sec.into()),
        };
        let w_res = dispatch_tool_with_recovery(
            "create_attempt",
            r#"{"course_id":"_10_1","column_id":"_20_1","text":"hi"}"#,
            &cfg(),
            &write_stale_creds,
            &write_401_http,
        )
        .unwrap();
        assert!(!w_res.is_error);
        assert_eq!(write_401_http.calls.borrow().len(), 3);

        // 4. Write tool MUST NOT retry on non-401 HTTP errors (e.g. 500 or 403).
        for status in [400u16, 403, 500] {
            let no_retry_http =
                MockHttp::new(move |_| json_resp(status, json!({ "message": "err" })));
            let err = dispatch_tool_with_recovery(
                "create_attempt",
                r#"{"course_id":"_10_1","column_id":"_20_1"}"#,
                &cfg(),
                &refresh_creds,
                &no_retry_http,
            )
            .unwrap_err();
            assert!(format!("{err:?}").contains(&status.to_string()));
            assert_eq!(no_retry_http.calls.borrow().len(), 1);
        }
    }

    #[test]
    fn all_25_http_tools_dispatch_expected_requests() {
        let creds = BlackboardCredentials {
            access_token: Some("tok-1".into()),
            ..Default::default()
        };
        let http = MockHttp::new(|call| json_resp(200, json!({ "ok": true, "url": call.url })));

        type ToolCase = (
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            Option<&'static [&'static str]>,
        );
        let cases: Vec<ToolCase> = vec![
            (
                "get_current_user",
                r#"{"fields":"id,userName"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/users/me?fields=id%2CuserName",
                None,
            ),
            (
                "list_courses",
                r#"{"expand":"course","limit":20,"offset":5}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/users/me/courses?expand=course&limit=20&offset=5",
                None,
            ),
            (
                "get_course",
                r#"{"course_id":"_10_1","fields":"id,name"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v3/courses/_10_1?fields=id%2Cname",
                None,
            ),
            (
                "list_course_contents",
                r#"{"course_id":"_10_1","content_id":"_20_1","recursive":true}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/contents/_20_1/children?recursive=true",
                None,
            ),
            (
                "get_content_detail",
                r#"{"course_id":"_10_1","content_id":"_20_1"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/contents/_20_1",
                None,
            ),
            (
                "list_content_attachments",
                r#"{"course_id":"_10_1","content_id":"_20_1","limit":10}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/contents/_20_1/attachments?limit=10",
                None,
            ),
            (
                "list_gradebook_columns",
                r#"{"course_id":"_10_1","content_id":"_20_1","display_name":"HW 1"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/columns?contentId=_20_1&displayName=HW%201",
                None,
            ),
            (
                "get_gradebook_column",
                r#"{"course_id":"_10_1","column_id":"_30_1"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/columns/_30_1",
                None,
            ),
            (
                "list_attempts",
                r#"{"course_id":"_10_1","column_id":"_30_1","user_id":"_99_1","attempt_statuses":"NeedsGrading"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/columns/_30_1/attempts?userId=_99_1&attemptStatuses=NeedsGrading",
                None,
            ),
            (
                "get_attempt",
                r#"{"course_id":"_10_1","column_id":"_30_1","attempt_id":"_40_1"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/columns/_30_1/attempts/_40_1",
                None,
            ),
            (
                "get_user_grades",
                r#"{"course_id":"_10_1","limit":50}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/users/me?limit=50",
                None,
            ),
            (
                "list_announcements",
                r#"{"course_id":"_10_1","limit":5}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/announcements?limit=5",
                None,
            ),
            (
                "list_discussions",
                r#"{"course_id":"_10_1"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/discussions",
                None,
            ),
            (
                "list_discussion_messages",
                r#"{"course_id":"_10_1","discussion_id":"_50_1","include_replies":true}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/discussions/_50_1/messages?includeReplies=true",
                None,
            ),
            (
                "list_calendar_items",
                r#"{"course_id":"_10_1","item_type":"Course","since":"2026-01-01T00:00:00Z"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/calendars/items?courseId=_10_1&type=Course&since=2026-01-01T00%3A00%3A00Z",
                None,
            ),
            (
                "list_course_members",
                r#"{"course_id":"_10_1","role":"Student","availability":"Yes"}"#,
                "GET",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/users?role=Student&availability.available=Yes",
                None,
            ),
            (
                "create_attempt",
                r#"{"course_id":"_10_1","column_id":"_30_1","user_id":"_99_1","status":"NeedsGrading","text":"answer"}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/columns/_30_1/attempts",
                Some(&[
                    r#""userId":"_99_1""#,
                    r#""status":"NeedsGrading""#,
                    r#""text":"answer""#,
                ]),
            ),
            (
                "update_attempt",
                r#"{"course_id":"_10_1","column_id":"_30_1","attempt_id":"_40_1","notes":"updated","score":95.5}"#,
                "PATCH",
                "https://bb.example.edu/learn/api/public/v2/courses/_10_1/gradebook/columns/_30_1/attempts/_40_1",
                Some(&[r#""notes":"updated""#, r#""score":95.5"#]),
            ),
            (
                "upload_file",
                r#"{"filename":"report.txt","filecontent_base64":"aGVsbG8=","content_type":"text/plain"}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/uploads",
                Some(&[
                    "Content-Disposition: form-data; name=\"file\"; filename=\"report.txt\"",
                    "Content-Type: text/plain",
                    "hello",
                ]),
            ),
            (
                "attach_attempt_file",
                r#"{"course_id":"_10_1","attempt_id":"_40_1","upload_id":"up-123","name":"report.txt"}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/gradebook/attempts/_40_1/files",
                Some(&[r#""uploadId":"up-123""#, r#""name":"report.txt""#]),
            ),
            (
                "post_discussion_message",
                r#"{"course_id":"_10_1","discussion_id":"_50_1","body":"hello thread","is_anonymous":false}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/discussions/_50_1/messages",
                Some(&[r#""body":"hello thread""#, r#""isAnonymous":false"#]),
            ),
            (
                "reply_discussion_message",
                r#"{"course_id":"_10_1","discussion_id":"_50_1","message_id":"_60_1","body":"reply text"}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/discussions/_50_1/messages/_60_1/replies",
                Some(&[r#""body":"reply text""#]),
            ),
            (
                "create_announcement",
                r#"{"title":"Notice","body":"Exam moved","draft":true}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/announcements",
                Some(&[
                    r#""title":"Notice""#,
                    r#""body":"Exam moved""#,
                    r#""draft":true"#,
                ]),
            ),
            (
                "create_calendar_item",
                r#"{"calendar_id":"PERSONAL","title":"Study","start":"2026-05-01T10:00:00Z","end":"2026-05-01T11:00:00Z","item_type":"Personal"}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/calendars/items",
                Some(&[r#""calendarId":"PERSONAL""#, r#""type":"Personal""#]),
            ),
            (
                "create_course_content",
                r#"{"course_id":"_10_1","parent_id":"_20_1","title":"Week 2","content_handler":"resource/x-bb-document","position":1}"#,
                "POST",
                "https://bb.example.edu/learn/api/public/v1/courses/_10_1/contents/_20_1/children",
                Some(&[
                    r#""title":"Week 2""#,
                    r#""contentHandler":{"id":"resource/x-bb-document"}"#,
                    r#""position":1"#,
                ]),
            ),
        ];
        assert_eq!(cases.len(), 25);

        for (idx, (tool, args, expected_method, expected_url, body_needles)) in
            cases.iter().enumerate()
        {
            let res = dispatch_tool(tool, args, &cfg(), &creds, "tok-1", &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error);

            let calls = http.calls.borrow();
            let recorded = &calls[idx];
            assert_eq!(
                recorded.method, *expected_method,
                "method mismatch for {tool}"
            );
            assert_eq!(recorded.url, *expected_url, "url mismatch for {tool}");
            assert_eq!(
                header_value(recorded, "authorization"),
                Some("Bearer tok-1")
            );
            if *tool == "upload_file" {
                let ct = header_value(recorded, "content-type").unwrap();
                assert!(ct.starts_with("multipart/form-data; boundary="));
            }
            if let Some(needles) = body_needles {
                let body_str = String::from_utf8(recorded.body.clone().unwrap()).unwrap();
                for needle in *needles {
                    assert!(
                        body_str.contains(needle),
                        "tool {tool} body missing {needle}: {body_str}"
                    );
                }
            }
        }
        assert_eq!(http.calls.borrow().len(), 25);

        // Extra branch checks: root list_course_contents, system list_announcements,
        // message replies, course-scoped create_announcement, root create_course_content.
        dispatch_tool(
            "list_course_contents",
            r#"{"course_id":"_10_1"}"#,
            &cfg(),
            &creds,
            "tok-1",
            &http,
        )
        .unwrap();
        dispatch_tool("list_announcements", "{}", &cfg(), &creds, "tok-1", &http).unwrap();
        dispatch_tool(
            "list_discussion_messages",
            r#"{"course_id":"_10_1","discussion_id":"_50_1","message_id":"_60_1"}"#,
            &cfg(),
            &creds,
            "tok-1",
            &http,
        )
        .unwrap();
        dispatch_tool(
            "create_announcement",
            r#"{"course_id":"_10_1","title":"Course Notice","body":"Hi"}"#,
            &cfg(),
            &creds,
            "tok-1",
            &http,
        )
        .unwrap();
        dispatch_tool(
            "create_course_content",
            r#"{"course_id":"_10_1","title":"Root Item"}"#,
            &cfg(),
            &creds,
            "tok-1",
            &http,
        )
        .unwrap();

        let calls = http.calls.borrow();
        assert_eq!(
            calls[25].url,
            "https://bb.example.edu/learn/api/public/v1/courses/_10_1/contents"
        );
        assert_eq!(
            calls[26].url,
            "https://bb.example.edu/learn/api/public/v1/announcements"
        );
        assert_eq!(
            calls[27].url,
            "https://bb.example.edu/learn/api/public/v1/courses/_10_1/discussions/_50_1/messages/_60_1/replies"
        );
        assert_eq!(
            calls[28].url,
            "https://bb.example.edu/learn/api/public/v1/courses/_10_1/announcements"
        );
        assert_eq!(
            calls[29].url,
            "https://bb.example.edu/learn/api/public/v1/courses/_10_1/contents"
        );
    }
}
