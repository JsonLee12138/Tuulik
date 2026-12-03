use std::sync::Arc;

use tuulik_core::{TriageSource, Urgency};

use crate::decision::{
    DecisionBackendKind, DecisionInput, DecisionOutput, DecisionSlot,
    JevApiConfig, LayaSidecarConfig, LayaSidecarSlot, SlotHealth,
};
use crate::error::AiError;
use crate::generative::{
    DirectApiConfig, DirectApiProtocol, DiscoveredModel, GenerativeSlot,
    ModelLatencyResult, StructuredPromptRequest, StructuredPromptResponse,
};
use crate::router::{AiRouter, DEFAULT_CONFIDENCE_THRESHOLD, RoutePath};

struct FakeDecisionSlot {
    confidence: f32,
    fail: bool,
}

impl DecisionSlot for FakeDecisionSlot {
    fn kind(&self) -> DecisionBackendKind {
        DecisionBackendKind::LayaSidecar
    }

    fn provider_name(&self) -> &'static str {
        "laya-test"
    }

    fn classify(
        &self,
        _input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        if self.fail {
            return Err(AiError::Unavailable {
                provider: "laya-test".to_owned(),
                reason: "sidecar offline".to_owned(),
            });
        }
        Ok(DecisionOutput {
            category_id: "collab".to_owned(),
            urgency: Urgency::Digest,
            merge_eligible: true,
            is_spam: false,
            is_verification: false,
            confidence: self.confidence,
            latency_ms: 8,
            provider_name: "laya-test".to_owned(),
        })
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        Ok(SlotHealth {
            provider_name: "laya-test".to_owned(),
            healthy: !self.fail,
            latency_ms: 2,
            detail: "ok".to_owned(),
        })
    }
}

struct FakeGenerativeSlot;

impl GenerativeSlot for FakeGenerativeSlot {
    fn provider_name(&self) -> &'static str {
        "openai-test"
    }

    fn generate_structured(
        &self,
        _request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        Ok(StructuredPromptResponse {
            category_id: "work".to_owned(),
            urgency: Urgency::Instant,
            summary: Some("Urgent partner proposal".to_owned()),
            confidence: 0.94,
            prompt_tokens: 320,
            completion_tokens: 48,
            latency_ms: 420,
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        Ok(vec![DiscoveredModel {
            id: "gpt-4.1-mini".to_owned(),
            display_name: "GPT-4.1 Mini".to_owned(),
        }])
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        Ok(ModelLatencyResult {
            model_id: model_id.to_owned(),
            latency_ms: 250,
        })
    }
}

fn sample_input(needs_deep_summary: bool) -> DecisionInput {
    DecisionInput {
        from_email: "notifications@github.com".to_owned(),
        subject: "Review requested".to_owned(),
        body_preview: "Please review PR #1".to_owned(),
        needs_deep_summary,
    }
}

#[test]
fn router_uses_l1_when_confident_and_escalates_on_low_confidence_or_summary() {
    let gen_slot: Arc<dyn GenerativeSlot> = Arc::new(FakeGenerativeSlot);

    // High confidence stays on L1 (0 tokens).
    let router_hi = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            confidence: 0.93,
            fail: false,
        })),
        gen_slot.clone(),
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let res = router_hi
        .route_triage(&sample_input(false))
        .expect("l1 route");
    assert_eq!(res.path, RoutePath::DecisionDirect);
    assert_eq!(res.source, TriageSource::L1Decision);
    assert_eq!(res.prompt_tokens, 0);

    // Deep summary request escalates to L2.
    let res_sum = router_hi
        .route_triage(&sample_input(true))
        .expect("summary route");
    assert_eq!(res_sum.path, RoutePath::EscalatedNeedsSummary);
    assert_eq!(res_sum.source, TriageSource::L2Llm);
    assert!(res_sum.summary.is_some());

    // Low confidence escalates to L2.
    let router_lo = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            confidence: 0.61,
            fail: false,
        })),
        gen_slot.clone(),
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let res_lo = router_lo
        .route_triage(&sample_input(false))
        .expect("low conf route");
    assert_eq!(res_lo.path, RoutePath::EscalatedLowConfidence);
    assert_eq!(res_lo.source, TriageSource::L2Llm);

    // Offline L1 seamlessly falls back to L2.
    let router_err = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            confidence: 0.99,
            fail: true,
        })),
        gen_slot,
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let res_err = router_err
        .route_triage(&sample_input(false))
        .expect("fallback route");
    assert_eq!(res_err.path, RoutePath::FallbackDecisionFailed);
    assert_eq!(res_err.source, TriageSource::L2Llm);
}

#[test]
fn router_supports_absent_decision_slot_and_lightweight_fallback() {
    let gen_slot: Arc<dyn GenerativeSlot> = Arc::new(FakeGenerativeSlot);

    let router_none =
        AiRouter::new(None, gen_slot.clone(), DEFAULT_CONFIDENCE_THRESHOLD);
    let res_none = router_none
        .route_triage(&sample_input(false))
        .expect("no l1 route");
    assert_eq!(res_none.path, RoutePath::FallbackNoDecisionSlot);
    assert_eq!(res_none.source, TriageSource::L2Llm);

    let router_fallback = AiRouter::with_lightweight_fallback(gen_slot);
    let res_fb = router_fallback
        .route_triage(&sample_input(false))
        .expect("lightweight fallback");
    assert_eq!(res_fb.path, RoutePath::DecisionDirect);
    assert!(res_fb.provider_name.starts_with("llm-fallback:"));

    let status = router_fallback.routing_status(0.72, 128);
    assert_eq!(status.generative_provider, "openai-test");
    assert!(status.decision_provider.starts_with("llm-fallback:"));
    assert_eq!(status.ai_calls_30d, 128);
}

#[test]
fn config_validation_and_secret_redaction() {
    assert!(
        LayaSidecarSlot::new(LayaSidecarConfig {
            endpoint_url: "https://remote.example.com".to_owned(),
            ..LayaSidecarConfig::default()
        })
        .is_err()
    );
    assert!(LayaSidecarSlot::new(LayaSidecarConfig::default()).is_ok());

    let jev = JevApiConfig::new(
        "https://api.jev.example",
        "jev-fast-v1",
        "jev-secret-key-999",
    )
    .expect("valid jev");
    let jev_debug = format!("{jev:?}");
    assert!(!jev_debug.contains("jev-secret-key-999"));
    assert!(jev_debug.contains("<redacted>"));

    let direct = DirectApiConfig::new(
        DirectApiProtocol::OpenAi,
        "https://api.openai.com/v1",
        "gpt-4.1-mini",
        "sk-openai-secret-123",
    )
    .expect("valid direct");
    let direct_debug = format!("{direct:?}");
    assert!(!direct_debug.contains("sk-openai-secret-123"));
    assert!(direct_debug.contains("<redacted>"));
}

#[cfg(feature = "ai-cli")]
#[test]
fn ai_cli_feature_builds_isolated_command_without_spawning() {
    use crate::cli_adapter::{AiCliConfig, AiCliSlot, AiCliTool};

    let slot = AiCliSlot::new(AiCliConfig {
        tool: AiCliTool::Codex,
        binary_override: None,
        model_id: Some("o4-mini".to_owned()),
        extra_args: vec!["--quiet".to_owned()],
    })
    .expect("valid cli slot");

    assert_eq!(slot.provider_name(), "ai-cli:codex");
    let cmd = slot
        .build_command(&StructuredPromptRequest {
            system_instruction: "classify".to_owned(),
            from_email: "ops@example.com".to_owned(),
            subject: "Alert".to_owned(),
            body_preview: "CPU 99%".to_owned(),
            max_output_tokens: 128,
        })
        .expect("build cmd");
    assert_eq!(cmd.get_program(), "codex");
    let args: Vec<_> = cmd.get_args().collect();
    assert_eq!(args, vec!["--quiet", "--model", "o4-mini"]);
}
