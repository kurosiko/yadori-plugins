pub mod canvas;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiHttpClient;

#[cfg(target_arch = "wasm32")]
impl canvas::HttpClient for WasiHttpClient {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<canvas::HttpResp, String> {
        let resp = yadori_plugin_sdk::http::request(method, url, headers, body)?;
        Ok(canvas::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: canvas::SiteSlot) -> canvas::CanvasCredentials {
    let (tok_key, refresh_key, client_id_key, client_secret_key) = slot.secret_keys();
    canvas::CanvasCredentials {
        token: yadori_plugin_sdk::secrets::get(tok_key),
        refresh_token: yadori_plugin_sdk::secrets::get(refresh_key),
        client_id: yadori_plugin_sdk::secrets::get(client_id_key),
        client_secret: yadori_plugin_sdk::secrets::get(client_secret_key),
    }
}

pub struct CanvasPlugin;

impl ToolHandler for CanvasPlugin {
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
            let config: canvas::CanvasMultiConfig =
                serde_json::from_str(&raw_cfg).map_err(|_| {
                    ToolError::NotConfigured(
                        "configure at least one Canvas site base_url in plugin configuration"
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
                "host stub: use canvas::tools::dispatch_multi_site_tool in native unit tests"
                    .into(),
            ))
        }
    }
}

export_plugin!(CanvasPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};
    use yadori_plugin_sdk::Content;

    use super::canvas::{
        ApiClient, CanvasConfig, CanvasCredentials, CanvasError, CanvasMultiConfig, HttpClient,
        HttpResp, SiteEntryConfig, SiteSlot, api_request, base64_decode, encode_pairs,
        percent_encode, validate_https_url,
    };
    use super::tools::{
        dispatch_multi_site_tool, dispatch_tool, dispatch_tool_with_recovery, list_tools,
    };

    #[derive(Debug, Clone)]
    struct RecordedReq {
        method: String,
        url: String,
    }

    type MockResponder =
        Box<dyn Fn(&str, &str, &[(&str, &str)], Option<&[u8]>) -> Result<HttpResp, String>>;

    struct MockHttp {
        calls: RefCell<Vec<RecordedReq>>,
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
            self.calls.borrow_mut().push(RecordedReq {
                method: method.to_string(),
                url: url.to_string(),
            });
            (self.responder)(method, url, headers, body)
        }
    }

    fn json_resp(status: u16, body: Value) -> Result<HttpResp, String> {
        Ok(HttpResp {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: body.to_string().into_bytes(),
        })
    }

    fn header_value<'a>(headers: &'a [(&str, &str)], key: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| *v)
    }

    fn cfg() -> CanvasConfig {
        CanvasConfig {
            base_url: "https://canvas.example.edu/".into(),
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
        assert_eq!(manifest["id"], "canvas");
        assert_eq!(manifest["version"], "0.1.0");
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);
        assert_eq!(manifest["permissions"]["notifications"], false);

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
            let public_name = format!("canvas__{}", tool.name);
            assert!(
                public_name.len() <= 64,
                "public name too long: {public_name}"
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
            let (t, r, id, sec) = slot.secret_keys();
            assert!(declared_keys.contains(t));
            assert!(declared_keys.contains(r));
            assert!(declared_keys.contains(id));
            assert!(declared_keys.contains(sec));
        }

        let manifest_by_name: BTreeMap<&str, &Value> = manifest_tools
            .iter()
            .map(|t| (t["name"].as_str().unwrap(), t))
            .collect();
        for rt in &runtime_tools {
            let mt = manifest_by_name[rt.name.as_str()];
            let is_read = mt["annotations"]["readOnlyHint"].as_bool().unwrap();
            assert_eq!(is_read, rt.annotations.read_only);
            assert_eq!(
                mt["annotations"]["destructiveHint"].as_bool().unwrap(),
                rt.annotations.destructive
            );
            assert_eq!(
                mt["annotations"]["idempotentHint"].as_bool().unwrap(),
                rt.annotations.idempotent
            );
            assert_eq!(
                mt["annotations"]["openWorldHint"].as_bool().unwrap(),
                rt.annotations.open_world
            );
            let expected_policy = if is_read { "allow" } else { "ask" };
            assert_eq!(mt["default_policy"].as_str().unwrap(), expected_policy);
        }
    }

    #[test]
    fn multi_site_routing_list_sites_and_secret_isolation() {
        let multi = CanvasMultiConfig {
            default_site: Some("lab".into()),
            site_label: Some("main-uni".into()),
            base_url: Some("https://canvas-a.example.edu/".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("lab".into()),
                base_url: "https://canvas-b.example.edu/subpath".into(),
            }),
            site_3: None,
            site_4: None,
        };

        let tok_a = "CANVAS_TOKEN_A_111";
        let tok_b = "CANVAS_TOKEN_B_222";
        let refresh_b = "CANVAS_REFRESH_B_333";
        let secret_b = "CANVAS_SECRET_B_444";

        let creds_map = BTreeMap::from([
            (
                SiteSlot::Primary,
                CanvasCredentials {
                    token: Some(tok_a.into()),
                    ..Default::default()
                },
            ),
            (
                SiteSlot::Site2,
                CanvasCredentials {
                    token: Some(tok_b.into()),
                    refresh_token: Some(refresh_b.into()),
                    client_id: Some("cid-b".into()),
                    client_secret: Some(secret_b.into()),
                },
            ),
        ]);
        let requested_slots = RefCell::new(Vec::new());
        let creds_for = |slot: SiteSlot| {
            requested_slots.borrow_mut().push(slot);
            creds_map.get(&slot).cloned().unwrap_or_default()
        };

        let http = MockHttp::new(|_method, url, headers, _body| {
            let auth = header_value(headers, "authorization").unwrap_or("");
            if url.starts_with("https://canvas-a.example.edu/api/v1/") {
                assert_eq!(auth, "Bearer CANVAS_TOKEN_A_111");
                json_resp(200, json!({ "site": "A" }))
            } else if url.starts_with("https://canvas-b.example.edu/subpath/api/v1/") {
                assert_eq!(auth, "Bearer CANVAS_TOKEN_B_222");
                json_resp(200, json!({ "site": "B" }))
            } else {
                Err(format!("unexpected url: {url}"))
            }
        });

        // list_sites performs 0 HTTP calls and leaks neither secrets nor URL paths.
        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let listed_text = extract_text(&listed);
        assert!(!listed_text.contains(tok_a));
        assert!(!listed_text.contains(tok_b));
        assert!(!listed_text.contains(refresh_b));
        assert!(!listed_text.contains(secret_b));
        assert!(!listed_text.contains("/subpath"));
        let listed_json: Value = serde_json::from_str(listed_text).unwrap();
        assert_eq!(listed_json["default_site"], "lab");
        assert_eq!(listed_json["sites"][0]["slot"], "primary");
        assert_eq!(listed_json["sites"][0]["alias"], "main-uni");
        assert_eq!(listed_json["sites"][0]["host"], "canvas-a.example.edu");
        assert_eq!(listed_json["sites"][0]["auth_mode"], "token");
        assert_eq!(listed_json["sites"][0]["is_default"], false);
        assert_eq!(listed_json["sites"][1]["slot"], "site_2");
        assert_eq!(listed_json["sites"][1]["alias"], "lab");
        assert_eq!(listed_json["sites"][1]["host"], "canvas-b.example.edu");
        assert_eq!(listed_json["sites"][1]["auth_mode"], "token+oauth_refresh");
        assert_eq!(listed_json["sites"][1]["is_default"], true);
        assert_eq!(http.calls.borrow().len(), 0);

        // Default site routes to lab (site_2) and loads ONLY site_2 credentials.
        requested_slots.borrow_mut().clear();
        let res_def =
            dispatch_multi_site_tool("get_user_profile", "{}", &multi, creds_for, &http).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_def)).unwrap()["site"],
            "B"
        );
        assert_eq!(*requested_slots.borrow(), vec![SiteSlot::Site2]);

        // Case-insensitive alias routes to primary and loads ONLY primary credentials.
        requested_slots.borrow_mut().clear();
        let res_a = dispatch_multi_site_tool(
            "get_user_profile",
            r#"{"site":"MAIN-UNI"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_a)).unwrap()["site"],
            "A"
        );
        assert_eq!(*requested_slots.borrow(), vec![SiteSlot::Primary]);

        // site_1 synonym routes to primary.
        requested_slots.borrow_mut().clear();
        let res_s1 = dispatch_multi_site_tool(
            "get_user_profile",
            r#"{"site":"site_1"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_s1)).unwrap()["site"],
            "A"
        );
        assert_eq!(*requested_slots.borrow(), vec![SiteSlot::Primary]);

        // Unknown site fails before loading secrets or making HTTP calls, without leaking URL/secrets.
        requested_slots.borrow_mut().clear();
        let err = dispatch_multi_site_tool(
            "get_user_profile",
            r#"{"site":"unknown-uni"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap_err();
        let err_msg = format!("{err:?}");
        assert!(err_msg.contains("main-uni"));
        assert!(err_msg.contains("lab"));
        assert!(!err_msg.contains("canvas-a.example.edu"));
        assert!(!err_msg.contains("/subpath"));
        assert!(!err_msg.contains(tok_a));
        assert!(requested_slots.borrow().is_empty());
        assert_eq!(http.calls.borrow().len(), 3);
    }

    #[test]
    fn duplicate_and_reserved_site_aliases_are_rejected() {
        let dup = CanvasMultiConfig {
            site_label: Some("uni".into()),
            base_url: Some("https://canvas-a.example.edu".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("UNI".into()),
                base_url: "https://canvas-b.example.edu".into(),
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = CanvasMultiConfig {
            base_url: Some("https://canvas-a.example.edu".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                base_url: "https://canvas-b.example.edu".into(),
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());

        let empty = CanvasMultiConfig::default();
        assert!(matches!(
            empty.configured_sites(),
            Err(CanvasError::NotConfigured(_))
        ));
    }

    #[test]
    fn url_validation_encoding_base64_and_secret_redaction() {
        assert_eq!(percent_encode("a b/c+d=1"), "a%20b%2Fc%2Bd%3D1");
        assert_eq!(
            encode_pairs(&[
                ("include[]".into(), "total_scores".into()),
                ("q".into(), "hello world".into()),
            ]),
            "include%5B%5D=total_scores&q=hello%20world"
        );
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVs\nbG8=").unwrap(), b"hello");
        assert!(base64_decode("abc").is_err());
        assert!(base64_decode("ab$=").is_err());

        for bad in [
            "http://canvas.example.edu",
            "https://user:pass@canvas.example.edu",
            "https://canvas.example.edu?foo=bar",
            "https://canvas.example.edu#frag",
            "https://canvas.example.edu/with space",
            "https://",
        ] {
            assert!(
                CanvasConfig {
                    base_url: bad.into()
                }
                .normalized_base_url()
                .is_err(),
                "expected base_url rejection for {bad}"
            );
        }
        assert!(validate_https_url("http://files.example.com/upload").is_err());
        assert!(validate_https_url("https://files.example.com/upload?sig=1&exp=2").is_ok());
        assert!(validate_https_url("https://user@files.example.com/upload").is_err());
        assert!(validate_https_url("https://files.example.com/bad url").is_err());

        let tok = "SECRET_CANVAS_TOK_999";
        let refresh = "SECRET_REFRESH_888";
        let client_secret = "SECRET_CLIENT_777";
        let redact = [tok, refresh, client_secret];

        let transport_http = MockHttp::new(|_, _, _, _| {
            Err(
                "timeout carrying SECRET_CANVAS_TOK_999 SECRET_REFRESH_888 SECRET_CLIENT_777"
                    .into(),
            )
        });
        let cfg_val = cfg();
        let client_transport = ApiClient {
            config: &cfg_val,
            token: tok,
            redact_list: &redact,
            http: &transport_http,
        };
        let err = api_request(
            &client_transport,
            "GET",
            "/api/v1/users/self/profile",
            &[],
            None,
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains(tok));
        assert!(!msg.contains(refresh));
        assert!(!msg.contains(client_secret));

        let api_http = MockHttp::new(|_, _, _, _| {
            json_resp(
                403,
                json!({
                    "errors": [{ "message": "Forbidden for SECRET_CANVAS_TOK_999 / SECRET_CLIENT_777" }]
                }),
            )
        });
        let client_api = ApiClient {
            config: &cfg_val,
            token: tok,
            redact_list: &redact,
            http: &api_http,
        };
        let err =
            api_request(&client_api, "GET", "/api/v1/users/self/profile", &[], None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("403"));
        assert!(!msg.contains(tok));
        assert!(!msg.contains(client_secret));
    }

    #[test]
    fn oauth2_refresh_recovery_for_read_and_write_and_no_retry_on_non_401_write() {
        let stale = "STALE_ACCESS_TOK";
        let fresh = "FRESH_ACCESS_TOK";
        let refresh = "REFRESH_SENTINEL";
        let client_secret = "CLIENT_SECRET_SENTINEL";
        let creds = CanvasCredentials {
            token: Some(stale.into()),
            refresh_token: Some(refresh.into()),
            client_id: Some("my-client-id".into()),
            client_secret: Some(client_secret.into()),
        };

        let make_http = || {
            MockHttp::new(move |method, url, headers, body| {
                if url == "https://canvas.example.edu/login/oauth2/token" {
                    assert_eq!(method, "POST");
                    let form = std::str::from_utf8(body.unwrap()).unwrap();
                    assert!(form.contains("grant_type=refresh_token"));
                    assert!(form.contains("client_id=my-client-id"));
                    assert!(form.contains("client_secret=CLIENT_SECRET_SENTINEL"));
                    assert!(form.contains("refresh_token=REFRESH_SENTINEL"));
                    return json_resp(200, json!({ "access_token": fresh }));
                }
                let auth = header_value(headers, "authorization");
                if auth == Some("Bearer STALE_ACCESS_TOK") {
                    json_resp(
                        401,
                        json!({ "errors": [{ "message": "Invalid access token" }] }),
                    )
                } else {
                    assert_eq!(auth, Some("Bearer FRESH_ACCESS_TOK"));
                    json_resp(200, json!({ "ok": true }))
                }
            })
        };

        // Read tool recovers on 401.
        let read_http = make_http();
        let res = dispatch_tool_with_recovery("get_user_profile", "{}", &cfg(), &creds, &read_http)
            .unwrap();
        assert!(!res.is_error);
        assert_eq!(read_http.calls.borrow().len(), 3);
        assert_eq!(
            read_http.calls.borrow()[1].url,
            "https://canvas.example.edu/login/oauth2/token"
        );

        // Write tool recovers on pre-dispatch 401.
        let write_http = make_http();
        let res = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"course_id":10,"assignment_id":20,"submission_type":"online_text_entry","body":"hi"}"#,
            &cfg(),
            &creds,
            &write_http,
        )
        .unwrap();
        assert!(!res.is_error);
        assert_eq!(write_http.calls.borrow().len(), 3);

        // Non-401 error MUST NOT retry a write tool and MUST redact secrets.
        let err_http = MockHttp::new(|_, _, _, _| {
            json_resp(
                500,
                json!({ "message": "boom STALE_ACCESS_TOK REFRESH_SENTINEL CLIENT_SECRET_SENTINEL" }),
            )
        });
        let err = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"course_id":10,"assignment_id":20,"submission_type":"online_text_entry","body":"hi"}"#,
            &cfg(),
            &creds,
            &err_http,
        )
        .unwrap_err();
        let err_str = format!("{err:?}");
        assert!(!err_str.contains(stale));
        assert!(!err_str.contains(refresh));
        assert!(!err_str.contains(client_secret));
        assert_eq!(err_http.calls.borrow().len(), 1);
    }

    #[test]
    fn three_step_upload_cross_host_and_same_host_redirect_token_handling() {
        let token = "CANVAS_UPLOAD_BEARER_SECRET";

        // Cross-host redirect MUST NOT receive Bearer token.
        let cross_http = MockHttp::new(|method, url, headers, body| {
            if url
                == "https://canvas.example.edu/api/v1/courses/1/assignments/2/submissions/self/files"
            {
                assert_eq!(method, "POST");
                assert_eq!(
                    header_value(headers, "authorization"),
                    Some("Bearer CANVAS_UPLOAD_BEARER_SECRET")
                );
                let v: Value = serde_json::from_slice(body.unwrap()).unwrap();
                assert_eq!(v["name"], "report.txt");
                assert_eq!(v["size"], 11);
                assert_eq!(v["content_type"], "text/plain");
                return json_resp(
                    200,
                    json!({
                        "upload_url": "https://s3.example-storage.net/upload?k=1",
                        "upload_params": {
                            "key": "course_1/report.txt",
                            "policy": "abc123"
                        }
                    }),
                );
            }
            if url == "https://s3.example-storage.net/upload?k=1" {
                assert_eq!(method, "POST");
                assert!(header_value(headers, "authorization").is_none());
                let ct = header_value(headers, "content-type").unwrap();
                assert!(ct.starts_with("multipart/form-data; boundary="));
                let raw = String::from_utf8_lossy(body.unwrap());
                assert!(raw.contains("name=\"key\"\r\n\r\ncourse_1/report.txt"));
                assert!(raw.contains("name=\"policy\"\r\n\r\nabc123"));
                assert!(raw.contains("name=\"file\"; filename=\"report.txt\""));
                assert!(raw.contains("Content-Type: text/plain"));
                assert!(raw.contains("hello world"));
                return Ok(HttpResp {
                    status: 302,
                    headers: vec![(
                        "Location".into(),
                        "https://confirm.other-host.net/files/99/confirm".into(),
                    )],
                    body: Vec::new(),
                });
            }
            if url == "https://confirm.other-host.net/files/99/confirm" {
                assert_eq!(method, "GET");
                assert!(
                    header_value(headers, "authorization").is_none(),
                    "cross-host redirect must NOT leak Bearer token"
                );
                return json_resp(200, json!({ "id": 99, "display_name": "report.txt" }));
            }
            Err(format!("unexpected url: {url}"))
        });

        let res = dispatch_tool(
            "upload_submission_file",
            r#"{"course_id":1,"assignment_id":2,"filename":"report.txt","content_type":"text/plain","filecontent_base64":"aGVsbG8gd29ybGQ="}"#,
            &cfg(),
            token,
            &cross_http,
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(extract_text(&res)).unwrap();
        assert_eq!(parsed["id"], 99);
        assert_eq!(cross_http.calls.borrow().len(), 3);

        // Same-host redirect SHOULD receive Bearer token.
        let same_http = MockHttp::new(|method, url, headers, _body| {
            if url.ends_with("/submissions/self/files") {
                return json_resp(
                    200,
                    json!({
                        "upload_url": "https://s3.example-storage.net/upload",
                        "upload_params": { "key": "k" }
                    }),
                );
            }
            if url == "https://s3.example-storage.net/upload" {
                return Ok(HttpResp {
                    status: 303,
                    headers: vec![(
                        "location".into(),
                        "https://canvas.example.edu/api/v1/files/100".into(),
                    )],
                    body: Vec::new(),
                });
            }
            if url == "https://canvas.example.edu/api/v1/files/100" {
                assert_eq!(method, "GET");
                assert_eq!(
                    header_value(headers, "authorization"),
                    Some("Bearer CANVAS_UPLOAD_BEARER_SECRET")
                );
                return json_resp(200, json!({ "id": 100 }));
            }
            Err(format!("unexpected url: {url}"))
        });
        let res2 = dispatch_tool(
            "upload_submission_file",
            r#"{"course_id":1,"assignment_id":2,"filename":"a.bin","filecontent_base64":"AQID"}"#,
            &cfg(),
            token,
            &same_http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res2)).unwrap()["id"],
            100
        );
        assert_eq!(same_http.calls.borrow().len(), 3);
    }

    #[test]
    fn all_27_canvas_http_tools_dispatch_expected_endpoints() {
        let http = MockHttp::new(|method, url, headers, _body| {
            if url.ends_with("/submissions/self/files") {
                return json_resp(
                    200,
                    json!({
                        "upload_url": "https://upload.example.net/put",
                        "upload_params": { "k": "v" }
                    }),
                );
            }
            if url == "https://upload.example.net/put" {
                assert!(header_value(headers, "authorization").is_none());
                return json_resp(200, json!({ "id": 777 }));
            }
            assert_eq!(header_value(headers, "authorization"), Some("Bearer tok-1"));
            json_resp(200, json!({ "method": method, "url": url, "ok": true }))
        });

        let cases = vec![
            (
                "get_user_profile",
                "{}",
                "GET",
                "/api/v1/users/self/profile",
            ),
            (
                "list_courses",
                r#"{"enrollment_state":"active","per_page":20}"#,
                "GET",
                "/api/v1/courses?",
            ),
            (
                "get_todo_items",
                r#"{"per_page":10}"#,
                "GET",
                "/api/v1/users/self/todo?",
            ),
            (
                "list_planner_items",
                r#"{"start_date":"2026-01-01"}"#,
                "GET",
                "/api/v1/planner/items?",
            ),
            (
                "list_modules",
                r#"{"course_id":10,"include":["items"]}"#,
                "GET",
                "/api/v1/courses/10/modules?",
            ),
            (
                "list_module_items",
                r#"{"course_id":10,"module_id":11}"#,
                "GET",
                "/api/v1/courses/10/modules/11/items",
            ),
            (
                "list_course_files",
                r#"{"course_id":10,"sort":"name"}"#,
                "GET",
                "/api/v1/courses/10/files?",
            ),
            (
                "list_pages",
                r#"{"course_id":10,"published":true}"#,
                "GET",
                "/api/v1/courses/10/pages?",
            ),
            (
                "get_page",
                r#"{"course_id":10,"url_or_id":"week 1/intro"}"#,
                "GET",
                "/api/v1/courses/10/pages/week%201%2Fintro",
            ),
            (
                "list_assignments",
                r#"{"course_id":10,"bucket":"upcoming"}"#,
                "GET",
                "/api/v1/courses/10/assignments?",
            ),
            (
                "get_assignment_submission",
                r#"{"course_id":10,"assignment_id":20,"include":["submission_comments"]}"#,
                "GET",
                "/api/v1/courses/10/assignments/20/submissions/self?",
            ),
            (
                "get_grades",
                r#"{"course_id":10}"#,
                "GET",
                "/api/v1/courses/10/enrollments?",
            ),
            (
                "list_quizzes",
                r#"{"course_id":10}"#,
                "GET",
                "/api/v1/courses/10/quizzes",
            ),
            (
                "list_quiz_submissions",
                r#"{"course_id":10,"quiz_id":30}"#,
                "GET",
                "/api/v1/courses/10/quizzes/30/submissions",
            ),
            (
                "list_announcements",
                r#"{"course_ids":[10,12]}"#,
                "GET",
                "/api/v1/announcements?context_codes%5B%5D=course_10",
            ),
            (
                "list_discussions",
                r#"{"course_id":10}"#,
                "GET",
                "/api/v1/courses/10/discussion_topics",
            ),
            (
                "get_discussion_view",
                r#"{"course_id":10,"topic_id":40}"#,
                "GET",
                "/api/v1/courses/10/discussion_topics/40/view",
            ),
            (
                "submit_assignment",
                r#"{"course_id":10,"assignment_id":20,"submission_type":"online_upload","file_ids":[777],"comment":"done"}"#,
                "POST",
                "/api/v1/courses/10/assignments/20/submissions",
            ),
            (
                "upload_submission_file",
                r#"{"course_id":10,"assignment_id":20,"filename":"note.txt","filecontent_base64":"aGk="}"#,
                "POST",
                "/api/v1/courses/10/assignments/20/submissions/self/files",
            ),
            (
                "add_submission_comment",
                r#"{"course_id":10,"assignment_id":20,"comment":"please check"}"#,
                "PUT",
                "/api/v1/courses/10/assignments/20/submissions/self",
            ),
            (
                "start_quiz_submission",
                r#"{"course_id":10,"quiz_id":30}"#,
                "POST",
                "/api/v1/courses/10/quizzes/30/submissions",
            ),
            (
                "answer_quiz_questions",
                r#"{"quiz_submission_id":50,"attempt":1,"validation_token":"vt","quiz_questions":[{"id":1,"answer":"A"}]}"#,
                "POST",
                "/api/v1/quiz_submissions/50/questions",
            ),
            (
                "complete_quiz_submission",
                r#"{"course_id":10,"quiz_id":30,"submission_id":50,"attempt":1,"validation_token":"vt"}"#,
                "POST",
                "/api/v1/courses/10/quizzes/30/submissions/50/complete",
            ),
            (
                "post_discussion_entry",
                r#"{"course_id":10,"topic_id":40,"message":"hello"}"#,
                "POST",
                "/api/v1/courses/10/discussion_topics/40/entries",
            ),
            (
                "reply_discussion_entry",
                r#"{"course_id":10,"topic_id":40,"entry_id":41,"message":"reply"}"#,
                "POST",
                "/api/v1/courses/10/discussion_topics/40/entries/41/replies",
            ),
            (
                "create_planner_note",
                r#"{"title":"Review lecture 3","course_id":10}"#,
                "POST",
                "/api/v1/planner_notes",
            ),
            (
                "send_conversation",
                r#"{"recipients":["123"],"subject":"Question","body":"Hi"}"#,
                "POST",
                "/api/v1/conversations",
            ),
        ];
        assert_eq!(cases.len(), 27);

        let mut seen_idx = 0usize;
        for (tool, args, expected_method, expected_substr) in cases {
            let res = dispatch_tool(tool, args, &cfg(), "tok-1", &http)
                .unwrap_or_else(|e| panic!("tool {tool} failed: {e:?}"));
            assert!(!res.is_error);
            let calls = http.calls.borrow();
            let first = &calls[seen_idx];
            assert_eq!(first.method, expected_method, "method mismatch for {tool}");
            assert!(
                first.url.contains(expected_substr),
                "url mismatch for {tool}: {} did not contain {expected_substr}",
                first.url
            );
            seen_idx = calls.len();
        }
        // 27 tools: get_grades makes 2 GETs and upload_submission_file makes 2 POSTs (no redirect) => 29 total.
        assert_eq!(http.calls.borrow().len(), 29);
    }
}
