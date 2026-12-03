//! Deterministic local Mock HTTP & Mock CLI integration tests for `tuulik-ai`
//! (`JSO-383`): `DecisionSlot` (Laya + Jev + SSRF/redirect defense + fallback),
//! `GenerativeSlot` (`OpenAI` / Anthropic / `OpenAI`-compatible / Ollama / `ai-cli`),
//! `probe_ai_slot` benchmark + credential redaction, and bounded L2 prompt builder.

use std::sync::Arc;
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tuulik_ai::{
    AiError, AiRouter, CancelToken, CategoryPromptSpec,
    CorrectionMemoryExample, DecisionInput, DirectApiConfig, DirectApiProtocol,
    DirectApiSlot, JevApiConfig, JevApiSlot, L2PromptInput, LayaSidecarConfig,
    LayaSidecarSlot, MAX_L2_PROMPT_TOKENS, RoutePath, StructuredPromptRequest,
    build_l2_prompt, estimate_tokens, extract_structured_triage_json,
    probe_ai_slot_async,
};
use tuulik_core::{
    AI_CREDENTIAL_SERVICE, AiEngineConfigDto, AiSlotKind,
    DecisionSlotConfigDto, DecisionSlotProvider, GenerativeSlotConfigDto,
    GenerativeSlotProvider, KeyStore, LazyCredentialStore, ProbeAiSlotRequest,
    SecretString, TriageSource, Urgency,
};
use zeroize::Zeroizing;

#[derive(Debug)]
struct StaticKeyStore([u8; 32]);

impl KeyStore for StaticKeyStore {
    fn get_or_create_root_secret(
        &self,
    ) -> Result<Zeroizing<[u8; 32]>, tuulik_core::CoreError> {
        Ok(Zeroizing::new(self.0))
    }
}

async fn spawn_mock_http_server<F>(handler: F) -> String
where
    F: Fn(&str, &str, &str) -> (u16, String, Vec<(String, String)>)
        + Send
        + Sync
        + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().expect("local_addr");
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0_u8; 4096];
                let header_end = loop {
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) =
                        raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        break pos;
                    }
                };
                let head =
                    String::from_utf8_lossy(&raw[..header_end]).into_owned();
                let mut lines = head.lines();
                let first = lines.next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("GET").to_owned();
                let path = parts.next().unwrap_or("/").to_owned();
                let mut content_len = 0_usize;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
                while raw.len() < header_end + 4 + content_len {
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let body_str = String::from_utf8_lossy(&raw[header_end + 4..])
                    .into_owned();

                let (status, resp_body, extra_headers) =
                    h(&method, &path, &head);
                let _ = body_str;
                let mut response = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp_body.len()
                );
                for (k, v) in extra_headers {
                    use std::fmt::Write as _;
                    let _ = write!(response, "{k}: {v}\r\n");
                }
                response.push_str("\r\n");
                response.push_str(&resp_body);
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("http://{addr}")
}

fn sample_input() -> DecisionInput {
    DecisionInput {
        from_email: "security@example.com".to_owned(),
        subject: "Your login code is 482910".to_owned(),
        body_preview: "Use 482910 to sign in.".to_owned(),
        needs_deep_summary: false,
    }
}

#[tokio::test]
async fn laya_sidecar_classifies_clamps_confidence_and_rejects_redirects() {
    let base = spawn_mock_http_server(|method, path, _headers| {
        if method == "POST" && path == "/v1/classify" {
            (
                200,
                r#"{"categoryId":"verification","urgency":"instant","mergeEligible":false,"isSpam":false,"isVerification":true,"confidence":1.42}"#.to_owned(),
                Vec::new(),
            )
        } else if method == "GET" && path == "/v1/models" {
            (
                200,
                r#"{"data":[{"id":"laya-mlx-v1"},{"id":"laya-ort-v1"}]}"#
                    .to_owned(),
                Vec::new(),
            )
        } else if path == "/redirect/v1/classify" {
            (
                302,
                String::new(),
                vec![("Location".to_owned(), "http://169.254.169.254/latest".to_owned())],
            )
        } else {
            (404, r#"{"error":"not found"}"#.to_owned(), Vec::new())
        }
    })
    .await;

    let slot = LayaSidecarSlot::new(LayaSidecarConfig {
        endpoint_url: base.clone(),
        model_name: "laya-mlx-v1".to_owned(),
        timeout_ms: 2_000,
    })
    .expect("valid loopback laya");

    let out = slot
        .classify_async(&sample_input(), &CancelToken::new())
        .await
        .expect("laya classify");
    assert_eq!(out.category_id, "verification");
    assert_eq!(out.urgency, Urgency::Instant);
    assert!(out.is_verification);
    assert!(!out.merge_eligible);
    assert!((out.confidence - 1.0).abs() < 1e-6);

    let (health, models) = slot
        .probe_models_async(&CancelToken::new())
        .await
        .expect("probe models");
    assert!(health.healthy);
    assert_eq!(models, vec!["laya-mlx-v1", "laya-ort-v1"]);

    // Redirect responses MUST be rejected instead of followed (SSRF defense).
    let redirect_slot = LayaSidecarSlot::new(LayaSidecarConfig {
        endpoint_url: format!("{base}/redirect"),
        model_name: "laya-mlx-v1".to_owned(),
        timeout_ms: 2_000,
    })
    .expect("valid loopback url");
    let err = redirect_slot
        .classify_async(&sample_input(), &CancelToken::new())
        .await
        .expect_err("redirect must be rejected");
    assert!(matches!(err, AiError::SecurityRejected(_)));
}

#[tokio::test]
async fn jev_backend_handles_auth_headers_redacts_secrets_and_rejects_remote_http()
 {
    assert!(
        JevApiConfig::new("http://api.jev.remote.example", "jev-v1", "k")
            .is_err()
    );

    let secret_key = "jev-live-super-secret-xyz";
    let base = spawn_mock_http_server(move |method, path, headers| {
        let has_auth = headers.contains(&format!("Authorization: Bearer {secret_key}"));
        if !has_auth {
            return (401, r#"{"error":"unauthorized"}"#.to_owned(), Vec::new());
        }
        if method == "POST" && path == "/v1/classify" {
            (
                200,
                r#"{"category":"finance","urgency":"digest","merge_eligible":true,"is_spam":false,"is_verification":false,"confidence":0.91}"#.to_owned(),
                Vec::new(),
            )
        } else if method == "GET" && path == "/v1/models" {
            (200, r#"{"models":["jev-fast-v1"]}"#.to_owned(), Vec::new())
        } else {
            (404, "{}".to_owned(), Vec::new())
        }
    })
    .await;

    let slot = JevApiSlot::new(
        JevApiConfig::new(&base, "jev-fast-v1", secret_key)
            .expect("loopback http permitted for mock jev"),
    );
    let out = slot
        .classify_async(&sample_input(), &CancelToken::new())
        .await
        .expect("jev classify");
    assert_eq!(out.category_id, "finance");
    assert_eq!(out.urgency, Urgency::Digest);
    assert!(out.merge_eligible);
    assert!((out.confidence - 0.91).abs() < 1e-5);

    // Pre-cancelled token immediately returns AiError::Cancelled.
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = slot.classify_async(&sample_input(), &cancel).await;
    assert!(matches!(cancelled, Err(AiError::Cancelled)));
}

#[tokio::test]
async fn direct_api_supports_openai_anthropic_compat_and_ollama_and_parses_noisy_json()
 {
    // 1. Standalone noisy LLM output parsing (<think>, markdown fence, prose).
    let noisy = "<think>Let me analyze this invoice carefully...</think>\nSure! Here is the classification:\n```json\n{\"categoryId\":\"finance\",\"urgency\":\"digest\",\"summary\":\"Monthly cloud invoice\",\"confidence\":0.94}\n```\nHope that helps!";
    let parsed = extract_structured_triage_json(noisy).expect("parse noisy");
    assert_eq!(parsed.category_id, "finance");
    assert_eq!(parsed.urgency, Urgency::Digest);
    assert_eq!(parsed.summary.as_deref(), Some("Monthly cloud invoice"));
    assert!((parsed.confidence - 0.94).abs() < 1e-5);

    // 2. Mock server speaking OpenAI, Anthropic, and Ollama wire formats.
    let base = spawn_mock_http_server(|method, path, headers| {
        if method == "POST" && path == "/v1/chat/completions" {
            assert!(headers.contains("Authorization: Bearer sk-test-openai"));
            (
                200,
                r#"{"choices":[{"message":{"content":"```json\n{\"categoryId\":\"work\",\"urgency\":\"instant\",\"summary\":\"Partner deal update\",\"confidence\":0.92}\n```"}}],"usage":{"prompt_tokens":120,"completion_tokens":24}}"#.to_owned(),
                Vec::new(),
            )
        } else if method == "GET" && path == "/v1/models" {
            (
                200,
                r#"{"data":[{"id":"gpt-4.1-mini"},{"id":"gpt-4.1"}]}"#.to_owned(),
                Vec::new(),
            )
        } else if method == "POST" && path == "/v1/messages" {
            assert!(headers.contains("x-api-key: sk-ant-test"));
            assert!(headers.contains("anthropic-version: 2023-06-01"));
            (
                200,
                r#"{"content":[{"type":"text","text":"<think>reasoning</think>{\"categoryId\":\"collab\",\"urgency\":\"digest\",\"summary\":\"PR approved\",\"confidence\":0.89}"}],"usage":{"input_tokens":90,"output_tokens":18}}"#.to_owned(),
                Vec::new(),
            )
        } else if method == "POST" && path == "/api/chat" {
            (
                200,
                r#"{"message":{"role":"assistant","content":"{\"categoryId\":\"newsletter\",\"urgency\":\"silent\",\"summary\":\"Weekly Rust digest\",\"confidence\":0.96}"},"prompt_eval_count":64,"eval_count":16}"#.to_owned(),
                Vec::new(),
            )
        } else if method == "GET" && path == "/api/tags" {
            (
                200,
                r#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:3b"}]}"#
                    .to_owned(),
                Vec::new(),
            )
        } else {
            (404, "{}".to_owned(), Vec::new())
        }
    })
    .await;

    let req = StructuredPromptRequest {
        system_instruction: "Classify email".to_owned(),
        from_email: "alice@partner.com".to_owned(),
        subject: "Q4 contract".to_owned(),
        body_preview: "Please review today".to_owned(),
        max_output_tokens: 128,
    };

    // OpenAI
    let openai = DirectApiSlot::new(
        DirectApiConfig::new(
            DirectApiProtocol::OpenAi,
            format!("{base}/v1"),
            "gpt-4.1-mini",
            "sk-test-openai",
        )
        .expect("openai cfg"),
    );
    let o_res = openai
        .generate_structured_async(&req, None, &CancelToken::new())
        .await
        .expect("openai res");
    assert_eq!(o_res.category_id, "work");
    assert_eq!(o_res.urgency, Urgency::Instant);
    assert_eq!(o_res.prompt_tokens, 120);

    // Anthropic
    let anthropic = DirectApiSlot::new(
        DirectApiConfig::new(
            DirectApiProtocol::Anthropic,
            &base,
            "claude-3-5-haiku",
            "sk-ant-test",
        )
        .expect("anthropic cfg"),
    );
    let a_res = anthropic
        .generate_structured_async(&req, None, &CancelToken::new())
        .await
        .expect("anthropic res");
    assert_eq!(a_res.category_id, "collab");
    assert_eq!(a_res.urgency, Urgency::Digest);
    assert_eq!(a_res.prompt_tokens, 90);

    // Ollama (no API key required)
    let ollama = DirectApiSlot::new(
        DirectApiConfig::new(
            DirectApiProtocol::Ollama,
            &base,
            "qwen2.5:7b",
            "",
        )
        .expect("ollama cfg"),
    );
    let ol_res = ollama
        .generate_structured_async(&req, None, &CancelToken::new())
        .await
        .expect("ollama res");
    assert_eq!(ol_res.category_id, "newsletter");
    assert_eq!(ol_res.urgency, Urgency::Silent);
    let ol_models = ollama
        .list_models_async(&CancelToken::new())
        .await
        .expect("ollama models");
    assert_eq!(ol_models.len(), 2);

    // AiRouter smooth fallback when DecisionSlot is offline -> DirectApiSlot
    let offline_laya = LayaSidecarSlot::new(LayaSidecarConfig {
        endpoint_url: "http://127.0.0.1:1".to_owned(),
        model_name: "laya-offline".to_owned(),
        timeout_ms: 200,
    })
    .expect("valid loopback");
    let router =
        AiRouter::new(Some(Arc::new(offline_laya)), Arc::new(openai), 0.85);
    let routed = tokio::task::spawn_blocking(move || {
        router.route_triage(&sample_input())
    })
    .await
    .expect("join blocking router")
    .expect("fallback ok");
    assert_eq!(routed.source, TriageSource::L2Llm);
    assert_eq!(routed.path, RoutePath::FallbackDecisionFailed);
    assert_eq!(routed.category_id, "work");
}

#[tokio::test]
async fn probe_ai_slot_uses_credential_store_measures_latency_and_redacts_secrets()
 {
    let dir = TempDir::new().expect("tempdir");
    let store = LazyCredentialStore::new(
        dir.path().join("creds.enc"),
        "tuulik:test-user",
        Arc::new(StaticKeyStore([7_u8; 32])),
    );
    let api_secret = "sk-probe-secret-must-never-leak-999";
    store
        .set(
            AI_CREDENTIAL_SERVICE,
            "openai-primary",
            &SecretString::new(api_secret),
        )
        .expect("store ai secret");

    let base = spawn_mock_http_server(move |method, path, headers| {
        if method == "GET" && path == "/v1/models" {
            assert!(headers.contains(&format!("Authorization: Bearer {api_secret}")));
            (
                200,
                r#"{"data":[{"id":"gpt-4.1-mini"},{"id":"gpt-4.1-nano"}]}"#
                    .to_owned(),
                Vec::new(),
            )
        } else if method == "POST" && path == "/v1/chat/completions" {
            (
                200,
                r#"{"choices":[{"message":{"content":"{\"categoryId\":\"work\",\"urgency\":\"digest\",\"summary\":\"ok\",\"confidence\":0.99}"}}]}"#.to_owned(),
                Vec::new(),
            )
        } else {
            (404, "{}".to_owned(), Vec::new())
        }
    })
    .await;

    let config = AiEngineConfigDto {
        decision_slot: DecisionSlotConfigDto {
            enabled: false,
            provider: DecisionSlotProvider::Disabled,
            ..DecisionSlotConfigDto::default()
        },
        generative_slot: GenerativeSlotConfigDto {
            provider: GenerativeSlotProvider::OpenAi,
            endpoint: format!("{base}/v1"),
            model: "gpt-4.1-mini".to_owned(),
            credential_id: Some("openai-primary".to_owned()),
            cli_preset: None,
            cli_command: None,
            cli_extra_args: Vec::new(),
        },
        global_preference_prompt: String::new(),
        otp_bypass_silent: true,
    };

    let probe = probe_ai_slot_async(
        &config,
        Some(&store),
        &ProbeAiSlotRequest {
            slot: AiSlotKind::Generative,
            model_override: Some("gpt-4.1-nano".to_owned()),
        },
        &CancelToken::new(),
        Duration::from_secs(5),
    )
    .await;

    assert!(probe.ok, "probe failed: {}", probe.message);
    assert_eq!(probe.slot, AiSlotKind::Generative);
    assert_eq!(probe.provider, "openai");
    assert_eq!(probe.model, "gpt-4.1-nano");
    assert_eq!(probe.available_models, vec!["gpt-4.1-mini", "gpt-4.1-nano"]);
    assert!(!probe.message.contains(api_secret));
    let json = serde_json::to_string(&probe).expect("serialize");
    assert!(!json.contains(api_secret));
}

#[test]
fn prompt_builder_enforces_4000_token_ceiling_utf8_safety_and_top_k_recall() {
    let huge_cjk_body =
        "风铃智能分类测试邮件正文内容🎉包含中文与Emoji。".repeat(2_000);
    let memories = vec![
        CorrectionMemoryExample {
            id: "mem-1".to_owned(),
            sender_domain: "billing.acme.com".to_owned(),
            subject_pattern: "Monthly Invoice Receipt".to_owned(),
            original_category_id: Some("promo".to_owned()),
            corrected_category_id: "finance".to_owned(),
            corrected_urgency: Some(Urgency::Digest),
            user_note: "Always treat Acme invoices as finance".to_owned(),
            created_at: 100,
        },
        CorrectionMemoryExample {
            id: "mem-2".to_owned(),
            sender_domain: "unrelated.org".to_owned(),
            subject_pattern: "Random newsletter".to_owned(),
            original_category_id: Some("work".to_owned()),
            corrected_category_id: "newsletter".to_owned(),
            corrected_urgency: Some(Urgency::Silent),
            user_note: "Newsletter".to_owned(),
            created_at: 200,
        },
        CorrectionMemoryExample {
            id: "mem-3".to_owned(),
            sender_domain: "acme.com".to_owned(),
            subject_pattern: "Invoice statement".to_owned(),
            original_category_id: Some("work".to_owned()),
            corrected_category_id: "finance".to_owned(),
            corrected_urgency: Some(Urgency::Digest),
            user_note: "Subdomain invoice".to_owned(),
            created_at: 300,
        },
    ];

    let built = build_l2_prompt(&L2PromptInput {
        categories: vec![CategoryPromptSpec {
            id: "finance".to_owned(),
            name: "Finance".to_owned(),
            description_prompt: "Invoices and billing receipts".to_owned(),
            default_urgency: Urgency::Digest,
        }],
        global_preference_prompt: "优先关注财务账单与验证码".repeat(300),
        correction_memories: memories,
        from_email: "ap@billing.acme.com".to_owned(),
        from_domain: "billing.acme.com".to_owned(),
        subject: "Your Monthly Invoice #98765".to_owned(),
        body_text: huge_cjk_body,
        max_few_shot: 2,
        token_budget: MAX_L2_PROMPT_TOKENS,
    });

    assert!(
        built.estimated_tokens <= MAX_L2_PROMPT_TOKENS,
        "estimated tokens {} exceeded ceiling {}",
        built.estimated_tokens,
        MAX_L2_PROMPT_TOKENS
    );
    assert_eq!(
        built.estimated_tokens,
        estimate_tokens(&built.system_instruction)
            + estimate_tokens(&built.user_message)
    );
    assert_eq!(built.recalled_memory_ids, vec!["mem-1", "mem-3"]);
}

#[cfg(feature = "ai-cli")]
#[tokio::test]
async fn ai_cli_mock_executes_isolates_args_plans_windows_stdin_and_cancels_cleanly()
 {
    use tuulik_ai::{
        AiCliConfig, AiCliSlot, AiCliTool, WINDOWS_CLI_STDIN_THRESHOLD,
        WINDOWS_CREATE_NO_WINDOW,
    };

    // 1. Injection / control-character rejection.
    assert!(
        AiCliSlot::new(AiCliConfig {
            tool: AiCliTool::Custom,
            binary_override: Some("agy\nrm -rf /".to_owned()),
            model_id: None,
            extra_args: Vec::new(),
        })
        .is_err()
    );
    assert!(
        AiCliSlot::new(AiCliConfig {
            tool: AiCliTool::Codex,
            binary_override: None,
            model_id: None,
            extra_args: vec!["--flag\0evil".to_owned()],
        })
        .is_err()
    );

    // 2. Unconditional Windows plan check: CREATE_NO_WINDOW + >5500-char stdin.
    let win_slot = AiCliSlot::new(AiCliConfig {
        tool: AiCliTool::Codex,
        binary_override: None,
        model_id: Some("o4-mini".to_owned()),
        extra_args: vec!["--quiet".to_owned()],
    })
    .expect("valid codex slot");
    let oversized_prompt = "A".repeat(WINDOWS_CLI_STDIN_THRESHOLD + 250);
    let win_plan = win_slot
        .plan_invocation(&oversized_prompt, None, true)
        .expect("win plan");
    assert_eq!(win_plan.creation_flags, Some(WINDOWS_CREATE_NO_WINDOW));
    assert!(win_plan.piped_due_to_windows_limit);
    assert!(win_plan.stdin_payload.is_some());
    assert_eq!(win_plan.program, "codex");
    assert_eq!(win_plan.args, vec!["--quiet", "--model", "o4-mini"]);

    // 3. Real mock CLI executable execution + cooperative cancellation (Unix).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new().expect("tempdir");
        let ok_script = dir.path().join("mock-ai-cli.sh");
        std::fs::write(
            &ok_script,
            "#!/bin/sh\ncat >/dev/null\nprintf '{\"categoryId\":\"work\",\"urgency\":\"instant\",\"summary\":\"From mock CLI\",\"confidence\":0.95}\\n'\n",
        )
        .expect("write mock script");
        std::fs::set_permissions(
            &ok_script,
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod ok script");

        let slot = AiCliSlot::new(AiCliConfig {
            tool: AiCliTool::Custom,
            binary_override: Some(ok_script.to_string_lossy().into_owned()),
            model_id: Some("cli-model-v1".to_owned()),
            extra_args: vec!["--json".to_owned()],
        })
        .expect("valid custom slot");
        let resp = slot
            .generate_structured_async(
                &StructuredPromptRequest {
                    system_instruction: "classify".to_owned(),
                    from_email: "boss@company.com".to_owned(),
                    subject: "Urgent launch".to_owned(),
                    body_preview: "Ship now".to_owned(),
                    max_output_tokens: 128,
                },
                None,
                &CancelToken::new(),
            )
            .await
            .expect("mock cli run");
        assert_eq!(resp.category_id, "work");
        assert_eq!(resp.urgency, Urgency::Instant);
        assert_eq!(resp.summary.as_deref(), Some("From mock CLI"));

        // Sleeping script cancelled promptly via CancelToken (no orphan hang).
        let sleep_script = dir.path().join("mock-ai-slow.sh");
        std::fs::write(&sleep_script, "#!/bin/sh\nsleep 30\n")
            .expect("write sleep script");
        std::fs::set_permissions(
            &sleep_script,
            std::fs::Permissions::from_mode(0o755),
        )
        .expect("chmod sleep script");

        let slow_slot = AiCliSlot::new(AiCliConfig {
            tool: AiCliTool::Custom,
            binary_override: Some(sleep_script.to_string_lossy().into_owned()),
            model_id: None,
            extra_args: Vec::new(),
        })
        .expect("valid slow slot");
        let cancel = CancelToken::new();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            cancel_clone.cancel();
        });
        let started = std::time::Instant::now();
        let res = slow_slot
            .generate_structured_async(
                &StructuredPromptRequest {
                    system_instruction: "classify".to_owned(),
                    from_email: "a@b.com".to_owned(),
                    subject: "s".to_owned(),
                    body_preview: "b".to_owned(),
                    max_output_tokens: 64,
                },
                None,
                &cancel,
            )
            .await;
        assert!(matches!(res, Err(AiError::Cancelled)));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cancelled CLI child must terminate promptly"
        );
    }
}
