pub mod teams_edu;
pub mod tools;

use yadori_plugin_sdk::{CallContext, CallResult, ToolDef, ToolError, ToolHandler, export_plugin};

#[cfg(target_arch = "wasm32")]
struct WasiHttpClient;

#[cfg(target_arch = "wasm32")]
impl teams_edu::HttpClient for WasiHttpClient {
    fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<teams_edu::HttpResp, String> {
        let resp = yadori_plugin_sdk::http::request(method, url, headers, body)?;
        Ok(teams_edu::HttpResp {
            status: resp.status,
            headers: resp.headers,
            body: resp.body,
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn load_slot_credentials(slot: teams_edu::SiteSlot) -> teams_edu::TeamsEduCredentials {
    let (access_key, refresh_key, client_id_key, client_secret_key) = slot.secret_keys();
    teams_edu::TeamsEduCredentials {
        access_token: yadori_plugin_sdk::secrets::get(access_key),
        refresh_token: yadori_plugin_sdk::secrets::get(refresh_key),
        client_id: yadori_plugin_sdk::secrets::get(client_id_key),
        client_secret: yadori_plugin_sdk::secrets::get(client_secret_key),
    }
}

pub struct TeamsEduPlugin;

impl ToolHandler for TeamsEduPlugin {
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
            let trimmed_cfg = if raw_cfg.trim().is_empty() {
                "{}"
            } else {
                raw_cfg.as_str()
            };
            let config: teams_edu::TeamsEduMultiConfig = serde_json::from_str(trimmed_cfg)
                .map_err(|_| {
                    ToolError::InvalidInput("invalid Teams for Education configuration JSON".into())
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
                "host stub: use teams_edu::tools::dispatch_multi_site_tool in native unit tests"
                    .into(),
            ))
        }
    }
}

export_plugin!(TeamsEduPlugin);

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::{Value, json};
    use yadori_plugin_sdk::Content;

    use super::teams_edu::{
        DEFAULT_AUTH_BASE_URL, DEFAULT_BASE_URL, DEFAULT_SCOPE, DEFAULT_TENANT_ID, HttpClient,
        HttpResp, SiteEntryConfig, SiteSlot, TeamsEduConfig, TeamsEduCredentials, TeamsEduError,
        TeamsEduMultiConfig, build_query_string, encode_form, graph_request, percent_encode,
        refresh_access_token, resolve_access_token, validate_tenant_id,
    };
    use super::tools::{
        dispatch_multi_site_tool, dispatch_tool, dispatch_tool_with_recovery, list_tools,
    };

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    }

    type MockResponder = Box<dyn Fn(&RecordedRequest) -> Result<HttpResp, String>>;

    struct MockHttp {
        calls: RefCell<Vec<RecordedRequest>>,
        responder: MockResponder,
    }

    impl MockHttp {
        fn new<F>(f: F) -> Self
        where
            F: Fn(&RecordedRequest) -> Result<HttpResp, String> + 'static,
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
            let rec = RecordedRequest {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                    .collect(),
                body: body.map(<[u8]>::to_vec),
            };
            self.calls.borrow_mut().push(rec.clone());
            (self.responder)(&rec)
        }
    }

    fn json_resp(status: u16, value: Value) -> HttpResp {
        HttpResp {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }

    fn empty_resp(status: u16) -> HttpResp {
        HttpResp {
            status,
            headers: vec![],
            body: vec![],
        }
    }

    fn extract_text(res: &yadori_plugin_sdk::CallResult) -> &str {
        match &res.content[0] {
            Content::Text(s) => s,
            _ => panic!("expected text result"),
        }
    }

    fn header_value<'a>(req: &'a RecordedRequest, key: &str) -> Option<&'a str> {
        let target = key.to_ascii_lowercase();
        req.headers
            .iter()
            .find(|(k, _)| k == &target)
            .map(|(_, v)| v.as_str())
    }

    fn body_json(req: &RecordedRequest) -> Value {
        let bytes = req.body.as_ref().expect("expected request body");
        serde_json::from_slice(bytes).expect("expected valid JSON body")
    }

    fn body_text(req: &RecordedRequest) -> &str {
        std::str::from_utf8(req.body.as_ref().expect("expected request body")).unwrap()
    }

    fn test_creds(token: &str) -> TeamsEduCredentials {
        TeamsEduCredentials {
            access_token: Some(token.into()),
            refresh_token: None,
            client_id: None,
            client_secret: None,
        }
    }

    #[test]
    fn manifest_matches_runtime_tools_secrets_limits_and_policies() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        assert_eq!(manifest["schema_version"], 1);
        assert_eq!(manifest["id"], "teams_edu");
        assert_eq!(manifest["name"], "Teams for Education");
        assert_eq!(manifest["version"], "0.1.0");
        assert_eq!(manifest["permissions"]["notifications"], false);
        assert_eq!(manifest["permissions"]["storage"]["kind"], "private");
        assert_eq!(manifest["permissions"]["storage"]["quota_mb"], 10);
        assert_eq!(manifest["limits"]["memory_mb"], 64);
        assert_eq!(manifest["limits"]["timeout_ms"], 30000);
        assert_eq!(manifest["limits"]["max_output_kb"], 512);

        let network = manifest["permissions"]["network"].as_array().unwrap();
        let hosts: BTreeSet<&str> = network
            .iter()
            .map(|r| {
                assert_eq!(r["schemes"], json!(["https"]));
                assert_eq!(r["ports"], json!([443]));
                r["host"].as_str().unwrap()
            })
            .collect();
        assert!(hosts.contains("graph.microsoft.com"));
        assert!(hosts.contains("login.microsoftonline.com"));

        // Ensure config_schema has depth <= 1, no arrays, and no required fields in site_2..4.
        let props = manifest["config_schema"]["properties"].as_object().unwrap();
        for (k, v) in props {
            assert_ne!(v["type"], "array", "array disallowed in config_schema.{k}");
            if v["type"] == "object" {
                assert!(
                    v.get("required").is_none(),
                    "site entry {k} must not require any field"
                );
                for (sub_k, sub_v) in v["properties"].as_object().unwrap() {
                    assert_ne!(sub_v["type"], "object", "depth > 1 at {k}.{sub_k}");
                    assert_ne!(sub_v["type"], "array", "array disallowed at {k}.{sub_k}");
                }
            }
        }

        let manifest_tools = manifest["tools"].as_array().unwrap();
        let runtime_tools = list_tools();
        assert_eq!(runtime_tools.len(), 26);
        assert_eq!(manifest_tools.len(), 26);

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
            assert!(
                format!("teams_edu__{}", tool.name).len() <= 64,
                "tool name too long: {}",
                tool.name
            );
            let schema: Value = serde_json::from_str(&tool.input_schema).unwrap();
            if tool.name == "list_sites" {
                assert!(!tool.annotations.open_world);
                assert!(tool.annotations.read_only);
            } else {
                assert_eq!(schema["properties"]["site"]["type"], "string");
                assert!(tool.annotations.open_world);
            }
        }

        for t in manifest_tools {
            let is_read = t["annotations"]["readOnlyHint"].as_bool().unwrap();
            let expected = if is_read { "allow" } else { "ask" };
            assert_eq!(t["default_policy"].as_str().unwrap(), expected);
            if t["name"] == "list_sites" {
                assert_eq!(t["annotations"]["openWorldHint"], false);
            }
            assert!(
                !t["title"].as_str().unwrap().trim().is_empty(),
                "missing title for {}",
                t["name"]
            );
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
            let (a, r, cid, cs) = slot.secret_keys();
            assert!(declared_keys.contains(a));
            assert!(declared_keys.contains(r));
            assert!(declared_keys.contains(cid));
            assert!(declared_keys.contains(cs));
        }
    }

    #[test]
    fn empty_config_defaults_and_multi_site_routing_with_secret_isolation() {
        let empty: TeamsEduMultiConfig = serde_json::from_str("{}").unwrap();
        let resolved = empty.resolve_site(None).unwrap();
        assert_eq!(resolved.slot, SiteSlot::Primary);
        assert_eq!(resolved.config.tenant_id, DEFAULT_TENANT_ID);
        assert_eq!(resolved.config.base_url, DEFAULT_BASE_URL);
        assert_eq!(resolved.config.auth_base_url, DEFAULT_AUTH_BASE_URL);
        assert_eq!(resolved.host().unwrap(), "graph.microsoft.com");
        assert_eq!(resolved.auth_host().unwrap(), "login.microsoftonline.com");

        let http_empty = MockHttp::new(|_| Err("unexpected http call".into()));
        let listed_empty = dispatch_multi_site_tool(
            "list_sites",
            "{}",
            &empty,
            |_| TeamsEduCredentials::default(),
            &http_empty,
        )
        .unwrap();
        let listed_empty_json: Value = serde_json::from_str(extract_text(&listed_empty)).unwrap();
        assert_eq!(listed_empty_json["default_site"], "primary");
        assert_eq!(listed_empty_json["sites"][0]["host"], "graph.microsoft.com");
        assert_eq!(
            listed_empty_json["sites"][0]["auth_host"],
            "login.microsoftonline.com"
        );
        assert_eq!(listed_empty_json["sites"][0]["tenant_id"], "common");
        assert_eq!(listed_empty_json["sites"][0]["auth_mode"], "unconfigured");
        assert_eq!(http_empty.calls.borrow().len(), 0);

        // Multi-account config with site_2 omitting URLs (defaults to official Microsoft endpoints).
        let multi: TeamsEduMultiConfig = serde_json::from_value(json!({
            "default_site": "grad",
            "site_label": "undergrad",
            "tenant_id": "tenant-undergrad",
            "base_url": "https://graph-a.example.edu/custom/prefix",
            "auth_base_url": "https://login-a.example.edu/auth/prefix",
            "site_2": {
                "alias": "grad"
            },
            "site_3": {}
        }))
        .unwrap();

        let tok_a = "ACCESS_A_SENTINEL_111";
        let ref_a = "REFRESH_A_SENTINEL_222";
        let cs_a = "CLIENT_SECRET_A_SENTINEL_333";
        let tok_b = "ACCESS_B_SENTINEL_444";

        let creds_map = BTreeMap::from([
            (
                SiteSlot::Primary,
                TeamsEduCredentials {
                    access_token: Some(tok_a.into()),
                    refresh_token: Some(ref_a.into()),
                    client_id: Some("cid-a".into()),
                    client_secret: Some(cs_a.into()),
                },
            ),
            (
                SiteSlot::Site2,
                TeamsEduCredentials {
                    access_token: Some(tok_b.into()),
                    refresh_token: None,
                    client_id: None,
                    client_secret: None,
                },
            ),
        ]);
        let loaded_slots = RefCell::new(Vec::new());
        let creds_for = |slot: SiteSlot| {
            loaded_slots.borrow_mut().push(slot);
            creds_map.get(&slot).cloned().unwrap_or_default()
        };

        let http = MockHttp::new(|req| {
            let auth = header_value(req, "authorization").unwrap_or("");
            if req
                .url
                .starts_with("https://graph-a.example.edu/custom/prefix/")
            {
                assert_eq!(auth, "Bearer ACCESS_A_SENTINEL_111");
                Ok(json_resp(200, json!({ "account": "A" })))
            } else if req.url.starts_with("https://graph.microsoft.com/") {
                assert_eq!(auth, "Bearer ACCESS_B_SENTINEL_444");
                Ok(json_resp(200, json!({ "account": "B" })))
            } else {
                Err(format!("unexpected url: {}", req.url))
            }
        });

        // 1. list_sites performs 0 HTTP calls and leaks no secrets or URL paths.
        let listed =
            dispatch_multi_site_tool("list_sites", "{}", &multi, creds_for, &http).unwrap();
        let text = extract_text(&listed);
        assert!(!text.contains(tok_a));
        assert!(!text.contains(ref_a));
        assert!(!text.contains(cs_a));
        assert!(!text.contains(tok_b));
        assert!(!text.contains("/custom/prefix"));
        assert!(!text.contains("/auth/prefix"));
        let j: Value = serde_json::from_str(text).unwrap();
        assert_eq!(j["default_site"], "grad");
        assert_eq!(j["sites"].as_array().unwrap().len(), 3);
        assert_eq!(j["sites"][0]["slot"], "primary");
        assert_eq!(j["sites"][0]["host"], "graph-a.example.edu");
        assert_eq!(j["sites"][0]["auth_mode"], "access_token+refresh_token");
        assert_eq!(j["sites"][1]["slot"], "site_2");
        assert_eq!(j["sites"][1]["host"], "graph.microsoft.com");
        assert_eq!(j["sites"][1]["tenant_id"], "common");
        assert_eq!(j["sites"][1]["is_default"], true);
        assert_eq!(j["sites"][2]["slot"], "site_3");
        assert_eq!(j["sites"][2]["host"], "graph.microsoft.com");
        assert_eq!(http.calls.borrow().len(), 0);

        // 2. Default site routes to site_2 and loads ONLY site_2 secrets.
        loaded_slots.borrow_mut().clear();
        let res_def = dispatch_multi_site_tool("get_me", "{}", &multi, creds_for, &http).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_def)).unwrap()["account"],
            "B"
        );
        assert_eq!(*loaded_slots.borrow(), vec![SiteSlot::Site2]);

        // 3. Case-insensitive alias "UNDERGRAD" routes to primary and loads ONLY primary secrets.
        loaded_slots.borrow_mut().clear();
        let res_a = dispatch_multi_site_tool(
            "get_me",
            r#"{"site":"UNDERGRAD"}"#,
            &multi,
            creds_for,
            &http,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_a)).unwrap()["account"],
            "A"
        );
        assert_eq!(*loaded_slots.borrow(), vec![SiteSlot::Primary]);

        // 4. `site_1` synonym routes to primary.
        loaded_slots.borrow_mut().clear();
        let res_s1 =
            dispatch_multi_site_tool("get_me", r#"{"site":"site_1"}"#, &multi, creds_for, &http)
                .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res_s1)).unwrap()["account"],
            "A"
        );
        assert_eq!(*loaded_slots.borrow(), vec![SiteSlot::Primary]);

        // 5. Unknown site error lists aliases without leaking URLs, tenants, or secrets.
        loaded_slots.borrow_mut().clear();
        let err =
            dispatch_multi_site_tool("get_me", r#"{"site":"missing"}"#, &multi, creds_for, &http)
                .unwrap_err();
        let err_msg = format!("{err:?}");
        assert!(err_msg.contains("undergrad"));
        assert!(err_msg.contains("grad"));
        assert!(!err_msg.contains("graph-a.example.edu"));
        assert!(!err_msg.contains("tenant-undergrad"));
        assert!(!err_msg.contains(tok_a));
        assert!(loaded_slots.borrow().is_empty());
        assert_eq!(http.calls.borrow().len(), 3);
    }

    #[test]
    fn duplicate_and_reserved_aliases_are_rejected() {
        let dup = TeamsEduMultiConfig {
            site_label: Some("school".into()),
            site_2: Some(SiteEntryConfig {
                alias: Some("SCHOOL".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(dup.configured_sites().is_err());

        let reserved = TeamsEduMultiConfig {
            site_2: Some(SiteEntryConfig {
                alias: Some("primary".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(reserved.configured_sites().is_err());

        let reserved_syn = TeamsEduMultiConfig {
            site_3: Some(SiteEntryConfig {
                alias: Some("site_1".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(reserved_syn.configured_sites().is_err());
    }

    #[test]
    fn url_tenant_validation_encoding_and_secret_redaction() {
        assert_eq!(percent_encode("a/b c?d#e%f$g"), "a%2Fb%20c%3Fd%23e%25f%24g");
        assert_eq!(
            encode_form(&[("k".into(), "x+y/z 1".into()), ("a".into(), "b".into())]),
            "k=x%2By%2Fz%201&a=b"
        );
        assert_eq!(
            build_query_string(&[("$filter".into(), "status eq 'assigned'".into())]),
            "?$filter=status%20eq%20%27assigned%27"
        );

        for bad_url in [
            "http://graph.microsoft.com",
            "https://user:pass@graph.microsoft.com",
            "https://graph.microsoft.com?foo=bar",
            "https://graph.microsoft.com#frag",
            "https://graph.microsoft.com /v1.0",
            "https://",
        ] {
            assert!(
                TeamsEduConfig {
                    base_url: bad_url.into(),
                    ..Default::default()
                }
                .normalized_base_url()
                .is_err(),
                "expected base_url rejected: {bad_url}"
            );
            assert!(
                TeamsEduConfig {
                    auth_base_url: bad_url.into(),
                    ..Default::default()
                }
                .normalized_auth_base_url()
                .is_err(),
                "expected auth_base_url rejected: {bad_url}"
            );
        }

        for bad_tenant in [
            "",
            "   ",
            "a/b",
            "a\\b",
            "tenant id",
            "tid?x=1",
            "tid#frag",
            "..",
            "a..b",
            ".",
            "a@b",
            "a%2Fb",
        ] {
            assert!(
                validate_tenant_id(bad_tenant).is_err(),
                "expected tenant_id rejected: {bad_tenant:?}"
            );
        }
        assert_eq!(
            validate_tenant_id("contoso.onmicrosoft.com").unwrap(),
            "contoso.onmicrosoft.com"
        );

        // Redact ALL slot secrets (access_token, refresh_token, client_secret, active token).
        let creds = TeamsEduCredentials {
            access_token: Some("ACC_SECRET_1".into()),
            refresh_token: Some("REF_SECRET_2".into()),
            client_id: Some("public-cid".into()),
            client_secret: Some("CLI_SECRET_3".into()),
        };
        let active = "ACTIVE_SECRET_4";
        let leak = "bad ACC_SECRET_1 REF_SECRET_2 CLI_SECRET_3 ACTIVE_SECRET_4";

        let http_transport = MockHttp::new(move |_| Err(leak.into()));
        let err = graph_request(
            &TeamsEduConfig::default(),
            &creds,
            active,
            "GET",
            "/education/me",
            &[],
            None,
            &[],
            &http_transport,
        )
        .unwrap_err();
        let msg = err.to_string();
        for s in ["ACC_SECRET_1", "REF_SECRET_2", "CLI_SECRET_3", active] {
            assert!(!msg.contains(s), "transport error leaked {s}: {msg}");
        }

        let http_graph_err = MockHttp::new(move |_| {
            Ok(json_resp(
                403,
                json!({
                    "error": {
                        "code": "AccessDenied",
                        "message": leak
                    }
                }),
            ))
        });
        let err = graph_request(
            &TeamsEduConfig::default(),
            &creds,
            active,
            "GET",
            "/education/me",
            &[],
            None,
            &[],
            &http_graph_err,
        )
        .unwrap_err();
        let msg = err.to_string();
        for s in ["ACC_SECRET_1", "REF_SECRET_2", "CLI_SECRET_3", active] {
            assert!(!msg.contains(s), "Graph error leaked {s}: {msg}");
        }

        let http_oauth_err = MockHttp::new(move |_| {
            Ok(json_resp(
                400,
                json!({
                    "error": "invalid_grant",
                    "error_description": leak
                }),
            ))
        });
        let err =
            refresh_access_token(&TeamsEduConfig::default(), &creds, &http_oauth_err).unwrap_err();
        let msg = err.to_string();
        for s in ["ACC_SECRET_1", "REF_SECRET_2", "CLI_SECRET_3"] {
            assert!(!msg.contains(s), "OAuth error leaked {s}: {msg}");
        }
    }

    #[test]
    fn oauth2_refresh_without_access_token_and_with_optional_client_secret() {
        let cfg = TeamsEduConfig {
            tenant_id: "contoso.onmicrosoft.com".into(),
            ..Default::default()
        };
        let http = MockHttp::new(|req| {
            assert_eq!(req.method, "POST");
            assert_eq!(
                req.url,
                "https://login.microsoftonline.com/contoso.onmicrosoft.com/oauth2/v2.0/token"
            );
            assert_eq!(
                header_value(req, "content-type"),
                Some("application/x-www-form-urlencoded")
            );
            let form = body_text(req);
            assert!(form.contains("grant_type=refresh_token"));
            assert!(form.contains("client_id=cid-1"));
            assert!(form.contains("refresh_token=ref-1"));
            assert!(form.contains(&format!("scope={}", percent_encode(DEFAULT_SCOPE))));
            assert!(!form.contains("client_secret="));
            Ok(json_resp(200, json!({ "access_token": "minted-tok" })))
        });
        let creds = TeamsEduCredentials {
            access_token: None,
            refresh_token: Some("ref-1".into()),
            client_id: Some("cid-1".into()),
            client_secret: None,
        };
        assert_eq!(
            resolve_access_token(&cfg, &creds, &http).unwrap(),
            "minted-tok"
        );
        assert_eq!(http.calls.borrow().len(), 1);

        // End-to-end tool dispatch starting without access_token refreshes once then calls Graph.
        let http_e2e = MockHttp::new(|req| {
            if req.url.ends_with("/oauth2/v2.0/token") {
                assert!(body_text(req).contains("client_secret=sec-1"));
                Ok(json_resp(200, json!({ "access_token": "fresh-tok" })))
            } else {
                assert_eq!(header_value(req, "authorization"), Some("Bearer fresh-tok"));
                Ok(json_resp(200, json!({ "id": "me-1" })))
            }
        });
        let creds_with_secret = TeamsEduCredentials {
            access_token: None,
            refresh_token: Some("ref-1".into()),
            client_id: Some("cid-1".into()),
            client_secret: Some("sec-1".into()),
        };
        let res = dispatch_tool_with_recovery("get_me", "{}", &cfg, &creds_with_secret, &http_e2e)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(extract_text(&res)).unwrap()["id"],
            "me-1"
        );
        assert_eq!(http_e2e.calls.borrow().len(), 2);

        // Unconfigured credentials fail with NotConfigured.
        let empty_creds = TeamsEduCredentials::default();
        let err = refresh_access_token(&cfg, &empty_creds, &http_e2e).unwrap_err();
        assert!(matches!(err, TeamsEduError::NotConfigured(_)));
    }

    #[test]
    fn oauth2_refresh_recovery_retries_on_401_only() {
        let cfg = TeamsEduConfig {
            tenant_id: "my-tenant".into(),
            ..Default::default()
        };
        let stale = "STALE_ACCESS_TOK";
        let fresh = "FRESH_ACCESS_TOK";
        let ref_tok = "REFRESH_SENTINEL_TOK";
        let cli_sec = "CLIENT_SECRET_SENTINEL";
        let creds = TeamsEduCredentials {
            access_token: Some(stale.into()),
            refresh_token: Some(ref_tok.into()),
            client_id: Some("cid-9".into()),
            client_secret: Some(cli_sec.into()),
        };

        // 1. Read tool: 401 -> 1 refresh -> retry succeeds.
        let http_read = MockHttp::new(move |req| {
            if req.url.ends_with("/my-tenant/oauth2/v2.0/token") {
                return Ok(json_resp(200, json!({ "access_token": fresh })));
            }
            if header_value(req, "authorization") == Some("Bearer STALE_ACCESS_TOK") {
                Ok(json_resp(
                    401,
                    json!({ "error": { "code": "InvalidAuthenticationToken", "message": "expired" } }),
                ))
            } else {
                assert_eq!(
                    header_value(req, "authorization"),
                    Some("Bearer FRESH_ACCESS_TOK")
                );
                Ok(json_resp(200, json!({ "value": [] })))
            }
        });
        let ok = dispatch_tool_with_recovery("list_classes", "{}", &cfg, &creds, &http_read)
            .expect("read tool should recover from 401");
        assert!(!ok.is_error);
        let calls = http_read.calls.borrow();
        assert_eq!(calls.len(), 3);
        assert!(calls[1].url.ends_with("/my-tenant/oauth2/v2.0/token"));

        // 2. Write tool: 401 (PreDispatchTokenRejected) -> 1 refresh -> retry succeeds.
        let http_write_401 = MockHttp::new(move |req| {
            if req.url.ends_with("/my-tenant/oauth2/v2.0/token") {
                return Ok(json_resp(200, json!({ "access_token": fresh })));
            }
            if header_value(req, "authorization") == Some("Bearer STALE_ACCESS_TOK") {
                Ok(json_resp(
                    401,
                    json!({ "error": { "code": "InvalidAuthenticationToken", "message": "expired" } }),
                ))
            } else {
                Ok(empty_resp(204))
            }
        });
        let ok_write = dispatch_tool_with_recovery(
            "submit_assignment",
            r#"{"class_id":"c1","assignment_id":"a1","submission_id":"s1"}"#,
            &cfg,
            &creds,
            &http_write_401,
        )
        .expect("write tool should recover from pre-dispatch 401");
        assert!(!ok_write.is_error);
        assert_eq!(http_write_401.calls.borrow().len(), 3);

        // 3. Non-401 error (500 / 403) MUST NOT retry write tool (nor refresh).
        for status in [400, 403, 500] {
            let http_non_401 = MockHttp::new(move |_| {
                Ok(json_resp(
                    status,
                    json!({
                        "error": {
                            "code": "UpstreamError",
                            "message": "err STALE_ACCESS_TOK REFRESH_SENTINEL_TOK CLIENT_SECRET_SENTINEL"
                        }
                    }),
                ))
            });
            let err = dispatch_tool_with_recovery(
                "submit_assignment",
                r#"{"class_id":"c1","assignment_id":"a1","submission_id":"s1"}"#,
                &cfg,
                &creds,
                &http_non_401,
            )
            .unwrap_err();
            let err_str = format!("{err:?}");
            assert!(!err_str.contains(stale));
            assert!(!err_str.contains(ref_tok));
            assert!(!err_str.contains(cli_sec));
            assert_eq!(http_non_401.calls.borrow().len(), 1);
        }

        // 4. Refresh returning same token must not issue a duplicate Graph call.
        let http_same = MockHttp::new(move |req| {
            if req.url.ends_with("/oauth2/v2.0/token") {
                Ok(json_resp(200, json!({ "access_token": stale })))
            } else {
                Ok(json_resp(
                    401,
                    json!({ "error": { "code": "InvalidAuthenticationToken", "message": "expired" } }),
                ))
            }
        });
        assert!(dispatch_tool_with_recovery("get_me", "{}", &cfg, &creds, &http_same).is_err());
        assert_eq!(http_same.calls.borrow().len(), 2);

        // 5. Missing refresh_token -> 401 never triggers refresh.
        let no_ref = test_creds(stale);
        let http_no_ref = MockHttp::new(|_| Ok(json_resp(401, json!({}))));
        assert!(dispatch_tool_with_recovery("get_me", "{}", &cfg, &no_ref, &http_no_ref).is_err());
        assert_eq!(http_no_ref.calls.borrow().len(), 1);
    }

    #[test]
    fn all_25_graph_tools_dispatch_exact_method_path_query_and_body() {
        let cfg = TeamsEduConfig::default();
        let creds = test_creds("tok-dispatch");
        let http = MockHttp::new(|req| {
            if req.method == "DELETE"
                || req.url.ends_with("/submit")
                || req.url.ends_with("/unsubmit")
                || req.url.ends_with("/publish")
                || req.url.ends_with("/return")
                || req.url.ends_with("/reassign")
            {
                Ok(empty_resp(204))
            } else {
                Ok(json_resp(200, json!({ "ok": true })))
            }
        });

        let base = "https://graph.microsoft.com/v1.0";
        struct Case {
            tool: &'static str,
            args: Value,
            method: &'static str,
            url: String,
            expected_body: Option<Value>,
            expected_prefer: Option<&'static str>,
        }

        let cases = vec![
            Case {
                tool: "get_me",
                args: json!({ "select": "id,displayName" }),
                method: "GET",
                url: format!("{base}/education/me?$select=id%2CdisplayName"),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_classes",
                args: json!({ "filter": "displayName eq 'Math'", "select": "id", "orderby": "displayName", "top": 10 }),
                method: "GET",
                url: format!(
                    "{base}/education/me/classes?$filter=displayName%20eq%20%27Math%27&$select=id&$orderby=displayName&$top=10"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "get_class",
                args: json!({ "class_id": "cls/1", "select": "id,displayName" }),
                method: "GET",
                url: format!("{base}/education/classes/cls%2F1?$select=id%2CdisplayName"),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_class_members",
                args: json!({ "class_id": "c1", "filter": "primaryRole eq 'student'", "select": "id", "top": 50 }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/members?$filter=primaryRole%20eq%20%27student%27&$select=id&$top=50"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_class_teachers",
                args: json!({ "class_id": "c1", "select": "id,displayName", "top": 5 }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/teachers?$select=id%2CdisplayName&$top=5"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_my_assignments",
                args: json!({ "filter": "status eq 'assigned'", "select": "id,dueDateTime", "orderby": "dueDateTime", "top": 25 }),
                method: "GET",
                url: format!(
                    "{base}/education/me/assignments?$filter=status%20eq%20%27assigned%27&$select=id%2CdueDateTime&$orderby=dueDateTime&$top=25"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_class_assignments",
                args: json!({ "class_id": "c1", "filter": "status eq 'draft'", "select": "id", "orderby": "dueDateTime", "expand": "resources", "top": 15 }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/assignments?$filter=status%20eq%20%27draft%27&$select=id&$orderby=dueDateTime&$expand=resources&$top=15"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "get_assignment",
                args: json!({ "class_id": "c1", "assignment_id": "a 1", "select": "id", "expand": "rubric" }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/assignments/a%201?$select=id&$expand=rubric"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_assignment_resources",
                args: json!({ "class_id": "c1", "assignment_id": "a1" }),
                method: "GET",
                url: format!("{base}/education/classes/c1/assignments/a1/resources"),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "get_assignment_rubric",
                args: json!({ "class_id": "c1", "assignment_id": "a1" }),
                method: "GET",
                url: format!("{base}/education/classes/c1/assignments/a1/rubric"),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_submissions",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "filter": "status eq 'submitted'", "select": "id,status", "expand": "outcomes", "top": 30 }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/assignments/a1/submissions?$filter=status%20eq%20%27submitted%27&$select=id%2Cstatus&$expand=outcomes&$top=30"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "get_submission",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1", "select": "id", "expand": "resources,outcomes" }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/assignments/a1/submissions/s1?$select=id&$expand=resources%2Coutcomes"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_submission_outcomes",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1" }),
                method: "GET",
                url: format!("{base}/education/classes/c1/assignments/a1/submissions/s1/outcomes"),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_modules",
                args: json!({ "class_id": "c1", "filter": "status eq 'published'", "select": "id,displayName", "top": 20 }),
                method: "GET",
                url: format!(
                    "{base}/education/classes/c1/modules?$filter=status%20eq%20%27published%27&$select=id%2CdisplayName&$top=20"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "list_module_resources",
                args: json!({ "class_id": "c1", "module_id": "m1" }),
                method: "GET",
                url: format!("{base}/education/classes/c1/modules/m1/resources"),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "setup_submission_folder",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1" }),
                method: "POST",
                url: format!(
                    "{base}/education/classes/c1/assignments/a1/submissions/s1/setUpResourcesFolder"
                ),
                expected_body: Some(json!({})),
                expected_prefer: None,
            },
            Case {
                tool: "add_submission_resource",
                args: json!({
                    "class_id": "c1",
                    "assignment_id": "a1",
                    "submission_id": "s1",
                    "resource": {
                        "@odata.type": "#microsoft.graph.educationLinkResource",
                        "displayName": "Report",
                        "link": "https://example.edu/report"
                    }
                }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments/a1/submissions/s1/resources"),
                expected_body: Some(json!({
                    "resource": {
                        "@odata.type": "#microsoft.graph.educationLinkResource",
                        "displayName": "Report",
                        "link": "https://example.edu/report"
                    }
                })),
                expected_prefer: None,
            },
            Case {
                tool: "delete_submission_resource",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1", "resource_id": "r1" }),
                method: "DELETE",
                url: format!(
                    "{base}/education/classes/c1/assignments/a1/submissions/s1/resources/r1"
                ),
                expected_body: None,
                expected_prefer: None,
            },
            Case {
                tool: "submit_assignment",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1" }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments/a1/submissions/s1/submit"),
                expected_body: Some(json!({})),
                expected_prefer: None,
            },
            Case {
                tool: "unsubmit_assignment",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1" }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments/a1/submissions/s1/unsubmit"),
                expected_body: Some(json!({})),
                expected_prefer: None,
            },
            Case {
                tool: "create_assignment",
                args: json!({
                    "class_id": "c1",
                    "display_name": "Essay 1",
                    "instructions": "<p>Write 500 words</p>",
                    "instructions_content_type": "html",
                    "due_date_time": "2026-12-31T14:59:00Z",
                    "close_date_time": "2027-01-05T14:59:00Z",
                    "assign_date_time": "2026-12-25T00:00:00Z",
                    "allow_students_to_add_resources_to_submission": true,
                    "max_points": 100.0
                }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments"),
                expected_body: Some(json!({
                    "displayName": "Essay 1",
                    "instructions": {
                        "contentType": "html",
                        "content": "<p>Write 500 words</p>"
                    },
                    "dueDateTime": "2026-12-31T14:59:00Z",
                    "closeDateTime": "2027-01-05T14:59:00Z",
                    "assignDateTime": "2026-12-25T00:00:00Z",
                    "allowStudentsToAddResourcesToSubmission": true,
                    "grading": {
                        "@odata.type": "#microsoft.graph.educationAssignmentPointsGradeType",
                        "maxPoints": 100.0
                    }
                })),
                expected_prefer: None,
            },
            Case {
                tool: "publish_assignment",
                args: json!({ "class_id": "c1", "assignment_id": "a1" }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments/a1/publish"),
                expected_body: Some(json!({})),
                expected_prefer: None,
            },
            Case {
                tool: "update_submission_outcome",
                args: json!({
                    "class_id": "c1",
                    "assignment_id": "a1",
                    "submission_id": "s1",
                    "outcome_id": "o1",
                    "points": 88.5
                }),
                method: "PATCH",
                url: format!(
                    "{base}/education/classes/c1/assignments/a1/submissions/s1/outcomes/o1"
                ),
                expected_body: Some(json!({
                    "@odata.type": "#microsoft.graph.educationPointsOutcome",
                    "points": {
                        "@odata.type": "#microsoft.graph.educationAssignmentPointsGrade",
                        "points": 88.5
                    }
                })),
                expected_prefer: None,
            },
            Case {
                tool: "return_submission",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1" }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments/a1/submissions/s1/return"),
                expected_body: Some(json!({})),
                expected_prefer: None,
            },
            Case {
                tool: "reassign_submission",
                args: json!({ "class_id": "c1", "assignment_id": "a1", "submission_id": "s1" }),
                method: "POST",
                url: format!("{base}/education/classes/c1/assignments/a1/submissions/s1/reassign"),
                expected_body: Some(json!({})),
                expected_prefer: Some("include-unknown-enum-members"),
            },
        ];
        assert_eq!(cases.len(), 25);

        for (idx, case) in cases.iter().enumerate() {
            let res = dispatch_tool(
                case.tool,
                &case.args.to_string(),
                &cfg,
                &creds,
                "tok-dispatch",
                &http,
            )
            .unwrap_or_else(|e| panic!("tool {} failed: {e:?}", case.tool));
            assert!(!res.is_error);

            let calls = http.calls.borrow();
            let req = &calls[idx];
            assert_eq!(req.method, case.method, "method mismatch for {}", case.tool);
            assert_eq!(req.url, case.url, "url mismatch for {}", case.tool);
            assert_eq!(
                header_value(req, "authorization"),
                Some("Bearer tok-dispatch")
            );
            assert_eq!(
                header_value(req, "prefer"),
                case.expected_prefer,
                "prefer mismatch for {}",
                case.tool
            );
            match &case.expected_body {
                Some(expected) => {
                    assert_eq!(header_value(req, "content-type"), Some("application/json"));
                    assert_eq!(body_json(req), *expected, "body mismatch for {}", case.tool);
                }
                None => assert!(req.body.is_none(), "unexpected body for {}", case.tool),
            }
        }
        assert_eq!(http.calls.borrow().len(), 25);

        // Additional outcome branches: feedback and raw outcome, plus validation errors.
        let fb_res = dispatch_tool(
            "update_submission_outcome",
            &json!({
                "class_id": "c1",
                "assignment_id": "a1",
                "submission_id": "s1",
                "outcome_id": "o2",
                "feedback": "Well done!",
                "feedback_content_type": "text"
            })
            .to_string(),
            &cfg,
            &creds,
            "tok-dispatch",
            &http,
        )
        .unwrap();
        assert!(!fb_res.is_error);
        assert_eq!(
            body_json(http.calls.borrow().last().unwrap()),
            json!({
                "@odata.type": "#microsoft.graph.educationFeedbackOutcome",
                "feedback": {
                    "text": {
                        "contentType": "text",
                        "content": "Well done!"
                    }
                }
            })
        );

        let raw_err = dispatch_tool(
            "update_submission_outcome",
            &json!({
                "class_id": "c1",
                "assignment_id": "a1",
                "submission_id": "s1",
                "outcome_id": "o3",
                "points": 10.0,
                "feedback": "both"
            })
            .to_string(),
            &cfg,
            &creds,
            "tok-dispatch",
            &http,
        );
        assert!(raw_err.is_err());

        let missing_odata = dispatch_tool(
            "add_submission_resource",
            &json!({
                "class_id": "c1",
                "assignment_id": "a1",
                "submission_id": "s1",
                "resource": { "displayName": "No type" }
            })
            .to_string(),
            &cfg,
            &creds,
            "tok-dispatch",
            &http,
        );
        assert!(missing_odata.is_err());
    }
}
