pub mod classroom;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiHttpClient;

#[cfg(target_arch = "wasm32")]
impl classroom::HttpClient for WasiHttpClient {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<classroom::HttpResp, String> {
        let resp = yadori_plugin_sdk::http::request(method, url, headers, body)?;
        Ok(classroom::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: classroom::SiteSlot) -> classroom::ClassroomCredentials {
    let (access_key, refresh_key, client_id_key, client_secret_key) = slot.secret_keys();
    classroom::ClassroomCredentials {
        access_token: yadori_plugin_sdk::secrets::get(access_key),
        refresh_token: yadori_plugin_sdk::secrets::get(refresh_key),
        client_id: yadori_plugin_sdk::secrets::get(client_id_key),
        client_secret: yadori_plugin_sdk::secrets::get(client_secret_key),
    }
}

pub struct ClassroomPlugin;

impl ToolHandler for ClassroomPlugin {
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
            let trimmed = if raw_cfg.trim().is_empty() {
                "{}"
            } else {
                raw_cfg.as_str()
            };
            let config: classroom::ClassroomMultiConfig =
                serde_json::from_str(trimmed).map_err(|_| {
                    ToolError::InvalidInput("invalid Classroom plugin configuration JSON".into())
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
                "host stub: use classroom::tools::dispatch_multi_site_tool in native unit tests"
                    .into(),
            ))
        }
    }
}

export_plugin!(ClassroomPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};
    use yadori_plugin_sdk::Content;

    use super::classroom::{
        ApiRequest, ClassroomCredentials, ClassroomError, ClassroomMultiConfig,
        ClassroomSiteConfig, DEFAULT_BASE_URL, DEFAULT_TOKEN_URL, HttpClient, HttpResp,
        SiteEntryConfig, SiteSlot, build_query_string, call_api, encode_form, percent_encode,
        refresh_access_token,
    };
    use super::tools::{dispatch_multi_site_tool, dispatch_tool_with_recovery, list_tools};

    #[derive(Debug, Clone)]
    struct RecordedCall {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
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
                body: body.map(<[u8]>::to_vec),
            });
            (self.responder)(method, url, headers, body)
        }
    }

    fn json_resp(status: u16, value: Value) -> Result<HttpResp, String> {
        Ok(HttpResp {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        })
    }

    fn bearer_token(headers: &[(&str, &str)]) -> Option<String> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .and_then(|(_, v)| v.strip_prefix("Bearer "))
            .map(str::to_string)
    }

    fn creds_with_token(tok: &str) -> ClassroomCredentials {
        ClassroomCredentials {
            access_token: Some(tok.to_string()),
            ..Default::default()
        }
    }

    fn extract_text(res: &yadori_plugin_sdk::CallResult) -> &str {
        match &res.content[0] {
            Content::Text(s) => s,
            _ => panic!("expected text result"),
        }
    }

    fn parse_body_json(call: &RecordedCall) -> Value {
        serde_json::from_slice(call.body.as_deref().expect("expected request body")).unwrap()
    }

    #[test]
    fn manifest_matches_runtime_tools_secrets_limits_and_policies() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        assert_eq!(manifest["schema_version"], 1);
        assert_eq!(manifest["id"], "classroom");
        assert_eq!(manifest["name"], "Google Classroom");
        assert_eq!(manifest["version"], "0.1.0");
        assert_eq!(manifest["min_host_version"], "0.1.0");
        assert_eq!(manifest["permissions"]["notifications"], false);
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);

        let hosts: BTreeSet<&str> = manifest["permissions"]["network"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["host"].as_str().unwrap())
            .collect();
        assert_eq!(
            hosts,
            BTreeSet::from(["classroom.googleapis.com", "oauth2.googleapis.com"])
        );

        let manifest_tools = manifest["tools"].as_array().unwrap();
        let runtime_tools = list_tools();
        assert_eq!(manifest_tools.len(), 26);
        assert_eq!(runtime_tools.len(), 26);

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
        assert_eq!(write_count, 10);

        for tool in &runtime_tools {
            let full_name = format!("classroom__{}", tool.name);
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

        // All 16 slot-scoped secrets must be declared and optional.
        let secrets = manifest["secrets"].as_array().unwrap();
        assert_eq!(secrets.len(), 16);
        let declared_keys: BTreeSet<&str> = secrets
            .iter()
            .map(|s| {
                assert_eq!(s["required"], false);
                s["key"].as_str().unwrap()
            })
            .collect();
        for slot in SiteSlot::ALL {
            let (a, r, cid, csec) = slot.secret_keys();
            assert!(declared_keys.contains(a));
            assert!(declared_keys.contains(r));
            assert!(declared_keys.contains(cid));
            assert!(declared_keys.contains(csec));
        }

        let destructive_writes: BTreeSet<&str> = BTreeSet::from([
            "turn_in_submission",
            "reclaim_submission",
            "return_submission",
            "accept_invitation",
        ]);
        for t in manifest_tools {
            let name = t["name"].as_str().unwrap();
            let is_read = t["annotations"]["readOnlyHint"].as_bool().unwrap();
            let expected_policy = if is_read { "allow" } else { "ask" };
            assert_eq!(t["default_policy"].as_str().unwrap(), expected_policy);
            assert_eq!(
                t["annotations"]["destructiveHint"].as_bool().unwrap(),
                destructive_writes.contains(name),
                "unexpected destructiveHint for {name}"
            );
            if !is_read {
                assert_eq!(t["annotations"]["idempotentHint"], false);
            }
        }

        // Ensure config_schema has depth <= 1, no arrays, and no required fields in site_2..4.
        let props = manifest["config_schema"]["properties"].as_object().unwrap();
        for (k, v) in props {
            assert_ne!(v["type"], "array", "array disallowed in config_schema.{k}");
            if matches!(k.as_str(), "site_2" | "site_3" | "site_4") {
                assert!(
                    v.get("required").is_none(),
                    "{k} must have no required fields"
                );
                let nested = v["properties"].as_object().unwrap();
                for (nk, nv) in nested {
                    assert_ne!(nv["type"], "object", "depth > 1 at {k}.{nk}");
                    assert_ne!(nv["type"], "array", "array disallowed at {k}.{nk}");
                }
            }
        }
    }

    #[test]
    fn empty_config_defaults_to_official_google_endpoints() {
        let multi: ClassroomMultiConfig = serde_json::from_str("{}").unwrap();
        let resolved = multi.resolve_site(None).unwrap();
        assert_eq!(resolved.slot, SiteSlot::Primary);
        assert_eq!(
            resolved.config.normalized_base_url().unwrap(),
            DEFAULT_BASE_URL
        );
        assert_eq!(
            resolved.config.normalized_token_url().unwrap(),
            DEFAULT_TOKEN_URL
        );
        assert_eq!(resolved.host().unwrap(), "classroom.googleapis.com");

        let http = MockHttp::new(|_, _, _, _| json_resp(200, json!({ "id": "u1" })));
        let listed = dispatch_multi_site_tool(
            "list_sites",
            "{}",
            &multi,
            |_| ClassroomCredentials::default(),
            &http,
        )
        .unwrap();
        assert_eq!(http.calls.borrow().len(), 0);
        let parsed: Value = serde_json::from_str(extract_text(&listed)).unwrap();
        assert_eq!(parsed["default_site"], "primary");
        assert_eq!(parsed["sites"][0]["slot"], "primary");
        assert_eq!(parsed["sites"][0]["host"], "classroom.googleapis.com");
        assert_eq!(parsed["sites"][0]["is_default"], true);
        assert_eq!(parsed["sites"][0]["auth_mode"], "unconfigured");
    }

    #[test]
    fn multi_account_routing_list_sites_and_secret_isolation() {
        let multi: ClassroomMultiConfig = serde_json::from_value(json!({
            "default_site": "personal",
            "site_label": "uni",
            "account_email": "student@uni.example.edu",
            "base_url": "https://proxy.uni.example.edu/classroom",
            "site_2": {
                "alias": "personal",
                "account_email": "me@example.com"
            }
        }))
        .unwrap();

        let tok_a = "ACCESS_A_SENTINEL_111";
        let ref_a = "REFRESH_A_SENTINEL_222";
        let sec_a = "CLIENT_SEC_A_SENTINEL_333";
        let tok_b = "ACCESS_B_SENTINEL_444";

        let creds_map = BTreeMap::from([
            (
                SiteSlot::Primary,
                ClassroomCredentials {
                    access_token: Some(tok_a.into()),
                    refresh_token: Some(ref_a.into()),
                    client_id: Some("cid-a".into()),
                    client_secret: Some(sec_a.into()),
                },
            ),
            (SiteSlot::Site2, creds_with_token(tok_b)),
        ]);
        let creds_for = |slot: SiteSlot| creds_map.get(&slot).cloned().unwrap_or_default();

        let http = MockHttp::new(|_, url, headers, _| {
            let tok = bearer_token(headers).unwrap_or_default();
            if url.starts_with("https://proxy.uni.example.edu/classroom/") {
                assert_eq!(tok, "ACCESS_A_SENTINEL_111");
                json_resp(200, json!({ "account": "A" }))
            } else if url.starts_with("https://classroom.googleapis.com/") {
                assert_eq!(tok, "ACCESS_B_SENTINEL_444");
                json_resp(200, json!({ "account": "B" }))
            } else {
                Err(format!("unexpected url: {url}"))
            }
        });

        // 1. list_sites never leaks secrets or URL paths and performs 0 HTTP calls.
        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let text = extract_text(&listed);
        assert!(!text.contains(tok_a));
        assert!(!text.contains(ref_a));
        assert!(!text.contains(sec_a));
        assert!(!text.contains(tok_b));
        assert!(!text.contains("/classroom"));
        assert_eq!(http.calls.borrow().len(), 0);

        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["default_site"], "personal");
        assert_eq!(parsed["sites"][0]["slot"], "primary");
        assert_eq!(parsed["sites"][0]["alias"], "uni");
        assert_eq!(parsed["sites"][0]["host"], "proxy.uni.example.edu");
        assert_eq!(
            parsed["sites"][0]["account_email"],
            "student@uni.example.edu"
        );
        assert_eq!(
            parsed["sites"][0]["auth_mode"],
            "access_token+refresh_token"
        );
        assert_eq!(parsed["sites"][0]["is_default"], false);
        assert_eq!(parsed["sites"][1]["slot"], "site_2");
        assert_eq!(parsed["sites"][1]["alias"], "personal");
        assert_eq!(parsed["sites"][1]["host"], "classroom.googleapis.com");
        assert_eq!(parsed["sites"][1]["account_email"], "me@example.com");
        assert_eq!(parsed["sites"][1]["auth_mode"], "access_token");
        assert_eq!(parsed["sites"][1]["is_default"], true);

        // 2. Omitted `site` routes to default_site ("personal" -> site_2).
        let def_res =
            dispatch_multi_site_tool("get_user_profile", "{}", &multi, creds_for, &http).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&def_res)).unwrap()["account"],
            "B"
        );

        // 3. Case-insensitive alias "UNI" routes to primary with slot A token only.
        let uni_res = dispatch_multi_site_tool(
            "get_user_profile",
            r#"{"site":"UNI"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&uni_res)).unwrap()["account"],
            "A"
        );

        // 4. `site_1` synonym routes to primary.
        let s1_res = dispatch_multi_site_tool(
            "get_user_profile",
            r#"{"site":"site_1"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&s1_res)).unwrap()["account"],
            "A"
        );

        // 5. Unknown site fails before HTTP and never leaks URLs or secrets.
        let err = dispatch_multi_site_tool(
            "get_user_profile",
            r#"{"site":"missing"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(err_str.contains("uni"));
        assert!(err_str.contains("personal"));
        assert!(!err_str.contains("proxy.uni.example.edu"));
        assert!(!err_str.contains(tok_a));
        assert!(!err_str.contains(ref_a));
        assert!(!err_str.contains(sec_a));
        assert_eq!(http.calls.borrow().len(), 3);
    }

    #[test]
    fn duplicate_and_reserved_aliases_are_rejected() {
        let dup = ClassroomMultiConfig {
            site_label: Some("School".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("school".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = ClassroomMultiConfig {
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());
    }

    #[test]
    fn encoding_url_validation_and_secret_redaction() {
        assert_eq!(
            percent_encode("a/b c+d?e#f-_.~"),
            "a%2Fb%20c%2Bd%3Fe%23f-_.~"
        );
        assert_eq!(
            encode_form(&[
                ("grant_type".into(), "refresh_token".into()),
                ("secret".into(), "a+b/c=1".into()),
            ]),
            "grant_type=refresh_token&secret=a%2Bb%2Fc%3D1"
        );
        assert_eq!(
            build_query_string(&[
                ("courseStates".into(), "ACTIVE".into()),
                ("updateMask".into(), "assignedGrade,draftGrade".into()),
            ]),
            "?courseStates=ACTIVE&updateMask=assignedGrade%2CdraftGrade"
        );
        assert_eq!(build_query_string(&[]), "");

        for bad in [
            "http://classroom.googleapis.com",
            "https://user:pass@classroom.googleapis.com",
            "https://classroom.googleapis.com?x=1",
            "https://classroom.googleapis.com#frag",
            "https://classroom.googleapis.com /bad",
            "https://",
        ] {
            let base_cfg = ClassroomSiteConfig {
                base_url: bad.into(),
                token_url: DEFAULT_TOKEN_URL.into(),
            };
            assert!(
                base_cfg.normalized_base_url().is_err(),
                "expected err for base {bad}"
            );
            let tok_cfg = ClassroomSiteConfig {
                base_url: DEFAULT_BASE_URL.into(),
                token_url: bad.into(),
            };
            assert!(
                tok_cfg.normalized_token_url().is_err(),
                "expected err for token {bad}"
            );
        }

        let access = "TOK_SECRET_AAA";
        let refresh = "REF_SECRET_BBB";
        let client_secret = "CSEC_SECRET_CCC";
        let creds = ClassroomCredentials {
            access_token: Some(access.into()),
            refresh_token: Some(refresh.into()),
            client_id: Some("cid".into()),
            client_secret: Some(client_secret.into()),
        };

        let transport_http = MockHttp::new(move |_, _, _, _| {
            Err(format!("failed with {access} {refresh} {client_secret}"))
        });
        let err = call_api(
            &ClassroomSiteConfig::default(),
            access,
            &creds,
            ApiRequest {
                method: "GET",
                path: "/v1/courses",
                query: &[],
                json_body: None,
            },
            &transport_http,
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains(access));
        assert!(!msg.contains(refresh));
        assert!(!msg.contains(client_secret));

        let api_err_http = MockHttp::new(move |_, _, _, _| {
            json_resp(
                403,
                json!({
                    "error": {
                        "code": 403,
                        "status": "PERMISSION_DENIED",
                        "message": format!("bad {access} {refresh} {client_secret}")
                    }
                }),
            )
        });
        let err = call_api(
            &ClassroomSiteConfig::default(),
            access,
            &creds,
            ApiRequest {
                method: "GET",
                path: "/v1/courses",
                query: &[],
                json_body: None,
            },
            &api_err_http,
        )
        .unwrap_err();
        assert!(matches!(err, ClassroomError::Http { status: 403, .. }));
        let msg = err.to_string();
        assert!(!msg.contains(access));
        assert!(!msg.contains(refresh));
        assert!(!msg.contains(client_secret));

        let oauth_err_http = MockHttp::new(move |_, _, _, _| {
            json_resp(
                400,
                json!({
                    "error": "invalid_grant",
                    "error_description": format!("leaked {refresh} {client_secret}")
                }),
            )
        });
        let err = refresh_access_token(&ClassroomSiteConfig::default(), &creds, &oauth_err_http)
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("invalid_grant"));
        assert!(!msg.contains(refresh));
        assert!(!msg.contains(client_secret));
    }

    #[test]
    fn oauth2_refresh_recovery_for_read_write_and_missing_access_token() {
        let stale = "STALE_ACCESS_TOK";
        let fresh = "FRESH_ACCESS_TOK";
        let refresh = "REFRESH_TOK_SECRET";
        let client_secret = "CLIENT_SEC_SECRET";
        let creds = ClassroomCredentials {
            access_token: Some(stale.into()),
            refresh_token: Some(refresh.into()),
            client_id: Some("my-client-id".into()),
            client_secret: Some(client_secret.into()),
        };

        // 1. Read tool: 401 -> 1 refresh -> retry succeeds.
        let read_http = MockHttp::new(move |method, url, headers, body| {
            if url == DEFAULT_TOKEN_URL {
                assert_eq!(method, "POST");
                let form = std::str::from_utf8(body.unwrap()).unwrap();
                assert!(form.contains("grant_type=refresh_token"));
                assert!(form.contains(&format!("refresh_token={refresh}")));
                assert!(form.contains("client_id=my-client-id"));
                assert!(form.contains(&format!("client_secret={client_secret}")));
                return json_resp(200, json!({ "access_token": fresh }));
            }
            if bearer_token(headers).as_deref() == Some(stale) {
                json_resp(
                    401,
                    json!({ "error": { "status": "UNAUTHENTICATED", "message": "expired" } }),
                )
            } else {
                assert_eq!(bearer_token(headers).as_deref(), Some(fresh));
                json_resp(200, json!({ "courses": [] }))
            }
        });
        let res = dispatch_tool_with_recovery(
            "list_courses",
            "{}",
            &ClassroomSiteConfig::default(),
            &creds,
            &read_http,
        )
        .unwrap();
        assert!(!res.is_error);
        let calls = read_http.calls.borrow();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[1].url, DEFAULT_TOKEN_URL);
        assert!(calls[1].headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("content-type") && v == "application/x-www-form-urlencoded"
        }));

        // 2. Write tool: pre-dispatch 401 -> 1 refresh -> retry succeeds.
        let write_401_http = MockHttp::new(move |_, url, headers, _| {
            if url == DEFAULT_TOKEN_URL {
                return json_resp(200, json!({ "access_token": fresh }));
            }
            if bearer_token(headers).as_deref() == Some(stale) {
                json_resp(401, json!({ "error": { "status": "UNAUTHENTICATED" } }))
            } else {
                assert_eq!(bearer_token(headers).as_deref(), Some(fresh));
                json_resp(200, json!({}))
            }
        });
        let ok = dispatch_tool_with_recovery(
            "turn_in_submission",
            r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
            &ClassroomSiteConfig::default(),
            &creds,
            &write_401_http,
        )
        .unwrap();
        assert!(!ok.is_error);
        assert_eq!(write_401_http.calls.borrow().len(), 3);

        // 3. Write tool: non-401 (HTTP 500) MUST NOT retry.
        let write_500_http = MockHttp::new(move |_, _, _, _| {
            json_resp(
                500,
                json!({ "error": { "status": "INTERNAL", "message": format!("boom {stale} {refresh}") } }),
            )
        });
        let err = dispatch_tool_with_recovery(
            "turn_in_submission",
            r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
            &ClassroomSiteConfig::default(),
            &creds,
            &write_500_http,
        )
        .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(!err_str.contains(stale));
        assert!(!err_str.contains(refresh));
        assert_eq!(write_500_http.calls.borrow().len(), 1);

        // 4. Starting without access_token refreshes immediately and executes once.
        let refresh_only_creds = ClassroomCredentials {
            access_token: None,
            refresh_token: Some(refresh.into()),
            client_id: Some("my-client-id".into()),
            client_secret: Some(client_secret.into()),
        };
        let refresh_only_http = MockHttp::new(move |_, url, headers, _| {
            if url == DEFAULT_TOKEN_URL {
                json_resp(200, json!({ "access_token": fresh }))
            } else {
                assert_eq!(bearer_token(headers).as_deref(), Some(fresh));
                json_resp(200, json!({ "id": "me-id" }))
            }
        });
        let res = dispatch_tool_with_recovery(
            "get_user_profile",
            "{}",
            &ClassroomSiteConfig::default(),
            &refresh_only_creds,
            &refresh_only_http,
        )
        .unwrap();
        assert!(!res.is_error);
        assert_eq!(refresh_only_http.calls.borrow().len(), 2);

        // 5. Missing refresh credentials on 401 does not attempt token refresh.
        let no_refresh_http = MockHttp::new(|_, _, _, _| {
            json_resp(401, json!({ "error": { "status": "UNAUTHENTICATED" } }))
        });
        assert!(
            dispatch_tool_with_recovery(
                "list_courses",
                "{}",
                &ClassroomSiteConfig::default(),
                &creds_with_token(stale),
                &no_refresh_http,
            )
            .is_err()
        );
        assert_eq!(no_refresh_http.calls.borrow().len(), 1);

        // 6. Refresh returning the same stale token stops after 1 refresh attempt.
        let same_tok_http = MockHttp::new(move |_, url, _, _| {
            if url == DEFAULT_TOKEN_URL {
                json_resp(200, json!({ "access_token": stale }))
            } else {
                json_resp(401, json!({ "error": { "status": "UNAUTHENTICATED" } }))
            }
        });
        assert!(
            dispatch_tool_with_recovery(
                "list_courses",
                "{}",
                &ClassroomSiteConfig::default(),
                &creds,
                &same_tok_http,
            )
            .is_err()
        );
        assert_eq!(same_tok_http.calls.borrow().len(), 2);
    }

    #[test]
    fn all_25_classroom_http_tools_dispatch_expected_requests() {
        let http = MockHttp::new(|_, url, _, _| {
            if url.contains("/courseWork?") || url.ends_with("/courseWork") {
                json_resp(
                    200,
                    json!({
                        "courseWork": [
                            { "id": "w1", "title": "HW 1", "maxPoints": 100, "workType": "ASSIGNMENT", "state": "PUBLISHED" },
                            { "id": "w2", "title": "HW 2", "maxPoints": 50, "workType": "ASSIGNMENT", "state": "PUBLISHED" }
                        ]
                    }),
                )
            } else if url.contains("/courseWork/-/studentSubmissions") {
                json_resp(
                    200,
                    json!({
                        "studentSubmissions": [
                            { "id": "s1", "courseWorkId": "w1", "userId": "u1", "state": "RETURNED", "assignedGrade": 85.0, "draftGrade": 85.0 },
                            { "id": "s2", "courseWorkId": "w2", "userId": "u1", "state": "TURNED_IN" }
                        ]
                    }),
                )
            } else {
                json_resp(200, json!({ "ok": true }))
            }
        });

        let cfg = ClassroomSiteConfig::default();
        let creds = creds_with_token("tok-test");

        let cases: Vec<(&str, &str)> = vec![
            ("get_user_profile", r#"{"user_id":"user@example.com"}"#),
            (
                "list_courses",
                r#"{"student_id":"me","course_states":["ACTIVE","ARCHIVED"],"page_size":20,"page_token":"p1"}"#,
            ),
            ("get_course", r#"{"course_id":"c1"}"#),
            ("list_topics", r#"{"course_id":"c1","page_size":10}"#),
            (
                "list_announcements",
                r#"{"course_id":"c1","announcement_states":["PUBLISHED"],"order_by":"updateTime desc"}"#,
            ),
            (
                "list_course_materials",
                r#"{"course_id":"c1","material_states":["PUBLISHED"],"material_drive_id":"drv1","material_link":"https://example.com"}"#,
            ),
            (
                "get_course_material",
                r#"{"course_id":"c1","material_id":"m1"}"#,
            ),
            (
                "list_coursework",
                r#"{"course_id":"c1","coursework_states":["PUBLISHED","DRAFT"],"order_by":"dueDate asc"}"#,
            ),
            (
                "get_coursework",
                r#"{"course_id":"c1","coursework_id":"w1"}"#,
            ),
            (
                "list_submissions",
                r#"{"course_id":"c1","coursework_id":"-","user_id":"me","states":["TURNED_IN"],"late":"LATE_ONLY"}"#,
            ),
            (
                "get_submission",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
            ),
            (
                "list_grades",
                r#"{"course_id":"c1","user_id":"u1","page_size":50}"#,
            ),
            ("list_teachers", r#"{"course_id":"c1","page_size":15}"#),
            ("list_students", r#"{"course_id":"c1","page_size":30}"#),
            (
                "list_invitations",
                r#"{"user_id":"me","course_id":"c1","page_size":5}"#,
            ),
            (
                "turn_in_submission",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
            ),
            (
                "reclaim_submission",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
            ),
            (
                "modify_submission_attachments",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1","add_attachments":[{"link":{"url":"https://example.com/a"}},{"driveFile":{"id":"d1","title":"Doc"}},{"youTubeVideo":{"id":"yt1"}},{"form":{"formUrl":"https://forms.example.com/f"}}]}"#,
            ),
            (
                "patch_submission_grade",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1","assigned_grade":95.5,"draft_grade":90}"#,
            ),
            (
                "return_submission",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
            ),
            (
                "create_announcement",
                r#"{"course_id":"c1","text":"Hello class","state":"PUBLISHED"}"#,
            ),
            (
                "create_coursework",
                r#"{"course_id":"c1","title":"Lab 1","description":"Do it","max_points":100,"topic_id":"t1","state":"DRAFT"}"#,
            ),
            (
                "create_course_material",
                r#"{"course_id":"c1","title":"Slides","description":"Week 1","topic_id":"t1","state":"PUBLISHED"}"#,
            ),
            ("create_topic", r#"{"course_id":"c1","name":"Week 1"}"#),
            ("accept_invitation", r#"{"invitation_id":"inv-1"}"#),
        ];
        assert_eq!(cases.len(), 25);

        let mut results = BTreeMap::new();
        for (tool, args) in &cases {
            let res = dispatch_tool_with_recovery(tool, args, &cfg, &creds, &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error);
            results.insert(*tool, extract_text(&res).to_string());
        }

        // list_grades makes 2 GET calls; the other 24 tools make 1 call each = 26 calls total.
        let calls = http.calls.borrow();
        assert_eq!(calls.len(), 26);

        let expected: Vec<(&str, &str)> = vec![
            (
                "GET",
                "https://classroom.googleapis.com/v1/userProfiles/user%40example.com",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses?studentId=me&courseStates=ACTIVE&courseStates=ARCHIVED&pageSize=20&pageToken=p1",
            ),
            ("GET", "https://classroom.googleapis.com/v1/courses/c1"),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/topics?pageSize=10",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/announcements?announcementStates=PUBLISHED&orderBy=updateTime%20desc",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWorkMaterials?courseWorkMaterialStates=PUBLISHED&materialDriveId=drv1&materialLink=https%3A%2F%2Fexample.com",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWorkMaterials/m1",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork?courseWorkStates=PUBLISHED&courseWorkStates=DRAFT&orderBy=dueDate%20asc",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/-/studentSubmissions?userId=me&states=TURNED_IN&late=LATE_ONLY",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1/studentSubmissions/s1",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork?pageSize=50",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/-/studentSubmissions?userId=u1&pageSize=50",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/teachers?pageSize=15",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/courses/c1/students?pageSize=30",
            ),
            (
                "GET",
                "https://classroom.googleapis.com/v1/invitations?userId=me&courseId=c1&pageSize=5",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1/studentSubmissions/s1:turnIn",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1/studentSubmissions/s1:reclaim",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1/studentSubmissions/s1:modifyAttachments",
            ),
            (
                "PATCH",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1/studentSubmissions/s1?updateMask=assignedGrade%2CdraftGrade",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork/w1/studentSubmissions/s1:return",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/announcements",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/courseWork",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/courseWorkMaterials",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/courses/c1/topics",
            ),
            (
                "POST",
                "https://classroom.googleapis.com/v1/invitations/inv-1:accept",
            ),
        ];

        for (idx, (method, url)) in expected.iter().enumerate() {
            assert_eq!(calls[idx].method, *method, "method mismatch at call {idx}");
            assert_eq!(calls[idx].url, *url, "url mismatch at call {idx}");
            assert!(
                calls[idx].headers.iter().any(|(k, v)| {
                    k.eq_ignore_ascii_case("authorization") && v == "Bearer tok-test"
                }),
                "missing bearer auth header at call {idx}"
            );
        }

        // Verify aggregated grades output.
        let grades_json: Value = serde_json::from_str(&results["list_grades"]).unwrap();
        assert_eq!(grades_json["summary"]["graded_count"], 1);
        assert_eq!(grades_json["summary"]["total_submissions"], 2);
        assert_eq!(grades_json["summary"]["total_assigned_points"], 85.0);
        assert_eq!(grades_json["summary"]["total_max_points_graded"], 100.0);
        assert_eq!(grades_json["grades"][0]["title"], "HW 1");
        assert_eq!(grades_json["grades"][0]["max_points"], 100);
        assert_eq!(grades_json["grades"][1]["title"], "HW 2");

        // Verify JSON bodies for write calls.
        assert_eq!(parse_body_json(&calls[16]), json!({}));
        assert_eq!(parse_body_json(&calls[17]), json!({}));
        assert_eq!(
            parse_body_json(&calls[18]),
            json!({
                "addAttachments": [
                    { "link": { "url": "https://example.com/a" } },
                    { "driveFile": { "id": "d1", "title": "Doc" } },
                    { "youTubeVideo": { "id": "yt1" } },
                    { "form": { "formUrl": "https://forms.example.com/f" } }
                ]
            })
        );
        assert_eq!(
            parse_body_json(&calls[19]),
            json!({ "assignedGrade": 95.5, "draftGrade": 90.0 })
        );
        assert_eq!(parse_body_json(&calls[20]), json!({}));
        assert_eq!(
            parse_body_json(&calls[21]),
            json!({ "text": "Hello class", "state": "PUBLISHED" })
        );
        assert_eq!(
            parse_body_json(&calls[22]),
            json!({
                "title": "Lab 1",
                "workType": "ASSIGNMENT",
                "description": "Do it",
                "maxPoints": 100.0,
                "topicId": "t1",
                "state": "DRAFT"
            })
        );
        assert_eq!(
            parse_body_json(&calls[23]),
            json!({
                "title": "Slides",
                "description": "Week 1",
                "topicId": "t1",
                "state": "PUBLISHED"
            })
        );
        assert_eq!(parse_body_json(&calls[24]), json!({ "name": "Week 1" }));
        assert_eq!(parse_body_json(&calls[25]), json!({}));
    }

    #[test]
    fn input_validation_rejects_invalid_attachments_grades_and_segments() {
        let http = MockHttp::new(|_, _, _, _| json_resp(200, json!({})));
        let cfg = ClassroomSiteConfig::default();
        let creds = creds_with_token("tok");

        for bad_args in [
            r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1","add_attachments":[]}"#,
            r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1","add_attachments":[{"link":{"url":"https://a"},"driveFile":{"id":"d"}}]}"#,
            r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1","add_attachments":[{"unknown":{"id":"x"}}]}"#,
        ] {
            assert!(
                dispatch_tool_with_recovery(
                    "modify_submission_attachments",
                    bad_args,
                    &cfg,
                    &creds,
                    &http
                )
                .is_err()
            );
        }

        assert!(
            dispatch_tool_with_recovery(
                "patch_submission_grade",
                r#"{"course_id":"c1","coursework_id":"w1","submission_id":"s1"}"#,
                &cfg,
                &creds,
                &http,
            )
            .is_err()
        );
        assert!(
            dispatch_tool_with_recovery("get_course", r#"{"course_id":".."}"#, &cfg, &creds, &http)
                .is_err()
        );
        assert_eq!(http.calls.borrow().len(), 0);
    }
}
