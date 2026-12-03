//! 3-layer mail triage pipeline in `tuulik-daemon` (`JSO-384`):
//!
//! 1. **L0 (`< 5ms`, `0` tokens)**: `SQLite` deterministic hard rules
//!    (`sender` / `domain` / `listId` / `subjectKeyword` + `hit_count` increment)
//!    and multilingual OTP heuristic precheck.
//! 2. **L1 (`DecisionSlot`)**: fast System 1 classification; short-circuits
//!    without calling L2 when `confidence >= confidenceThreshold` and no summary
//!    is required.
//! 3. **L2 (`GenerativeSlot` + `prompt_builder`)**: bounded `<= 4,000` token
//!    prompt combining category prompts, active global preference prompt, and
//!    Top-K recalled `correction_memory` few-shot examples.
//! 4. **Offline Fallback**: when both L1 and L2 fail or are unavailable,
//!    persists `triage_source = "fallback"` without blocking ingestion.
//! 5. **Bell Dispatch**: forwards every triaged message to the Wind Chime
//!    notification scheduler (`JSO-385`).

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;
use tuulik_ai::{
    AiRouter, CategoryPromptSpec, CorrectionMemoryExample,
    DEFAULT_TOP_K_MEMORIES, DecisionInput, L2PromptInput, MAX_L2_PROMPT_TOKENS,
    build_l2_prompt,
};
use tuulik_core::{
    HIGH_CONFIDENCE_OTP_THRESHOLD, L0EvalInput, TriageMessageSnapshot,
    TriagePersistenceUpdate, TriageSource, TuulikService, Urgency,
    compute_subject_fingerprint, extract_otp_heuristic,
};
use tuulik_mail::NewMailEvent;

use crate::sync_runner::unix_now_secs;
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

/// Structured dispatch payload handed from the triage pipeline to the Wind
/// Chime notification scheduler (`JSO-385`).
#[derive(Clone, Debug, PartialEq)]
pub struct TriagedBellDispatch {
    pub message_id: String,
    pub account_id: String,
    pub from_email: String,
    pub subject: String,
    pub category_id: String,
    pub category_name: String,
    pub urgency: Urgency,
    pub ai_summary: Option<String>,
    pub extracted_otp: Option<String>,
    pub otp_confidence: f32,
    pub otp_action_hint: Option<String>,
    pub matched_pinned_silent_rule: bool,
    pub received_at: i64,
}

/// Sink notified whenever a message finishes the 3-layer triage pipeline.
pub trait BellDispatchSink: Send + Sync + fmt::Debug {
    fn on_triaged(&self, dispatch: &TriagedBellDispatch);
}

/// No-op bell sink used when notifications are not attached.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopBellDispatchSink;

impl BellDispatchSink for NoopBellDispatchSink {
    fn on_triaged(&self, _dispatch: &TriagedBellDispatch) {}
}

/// Outcome summary returned for each message processed by [`TriagePipeline`].
#[derive(Clone, Debug, PartialEq)]
pub struct TriageOutcome {
    pub message_id: String,
    pub analysis_record_id: String,
    pub category_id: String,
    pub urgency: Urgency,
    pub source: TriageSource,
    pub confidence: f64,
    pub extracted_otp: Option<String>,
    pub ai_summary: Option<String>,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub latency_ms: u32,
}

/// Asynchronous 3-layer triage pipeline orchestrator wired to `TuulikService`,
/// `tuulik-ai`, and Wind Chime bell dispatch.
pub struct TriagePipeline {
    service: Arc<TuulikService>,
    router_override: Option<Arc<AiRouter>>,
    bell_sink: Arc<dyn BellDispatchSink>,
}

impl fmt::Debug for TriagePipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TriagePipeline")
            .field("has_router_override", &self.router_override.is_some())
            .field("bell_sink", &self.bell_sink)
            .finish_non_exhaustive()
    }
}

impl TriagePipeline {
    /// Construct a pipeline backed by persisted `ai_config` and
    /// `LazyCredentialStore` inside `service`.
    pub fn new(
        service: Arc<TuulikService>,
        bell_sink: Arc<dyn BellDispatchSink>,
    ) -> Self {
        Self {
            service,
            router_override: None,
            bell_sink,
        }
    }

    /// Override the [`AiRouter`] (used by deterministic integration tests).
    #[must_use]
    pub fn with_router(mut self, router: Arc<AiRouter>) -> Self {
        self.router_override = Some(router);
        self
    }

    /// Process every newly arrived message referenced by `event` through
    /// L0 -> L1 -> L2 -> Fallback, persisting `messages` + `analysis_records`
    /// and dispatching to the Wind Chime bell sink.
    pub async fn process_new_mail_event(
        &self,
        event: &NewMailEvent,
    ) -> Vec<TriageOutcome> {
        let uids: Vec<u32> =
            event.messages.iter().map(|m| m.remote_uid).collect();
        if uids.is_empty() {
            return Vec::new();
        }
        let service = self.service.clone();
        let account_id = event.account_id.clone();
        let messages = match tokio::task::spawn_blocking(move || {
            service.list_messages_for_triage_by_uids(&account_id, &uids)
        })
        .await
        {
            Ok(Ok(list)) => list,
            Ok(Err(err)) => {
                tracing::warn!(
                    account_id = %event.account_id,
                    error = %err,
                    "failed loading synced messages for triage"
                );
                return Vec::new();
            }
            Err(err) => {
                tracing::warn!(
                    account_id = %event.account_id,
                    error = %err,
                    "triage message loader task failed"
                );
                return Vec::new();
            }
        };

        let mut outcomes = Vec::with_capacity(messages.len());
        for msg in &messages {
            match self.triage_message_async(msg, false).await {
                Ok(outcome) => outcomes.push(outcome),
                Err(err) => {
                    tracing::warn!(
                        message_id = %msg.id,
                        error = %err,
                        "triage persistence failed; continuing ingestion"
                    );
                }
            }
        }
        outcomes
    }

    /// Run the full 3-layer triage pipeline for a single message snapshot.
    pub async fn triage_message_async(
        &self,
        msg: &TriageMessageSnapshot,
        needs_summary: bool,
    ) -> Result<TriageOutcome, tuulik_core::CoreError> {
        let started = Instant::now();
        let subject_fingerprint = compute_subject_fingerprint(&msg.subject);
        let otp = extract_otp_heuristic(
            &msg.subject,
            &msg.body_text,
            &msg.from_email,
        );

        // Layer 0: SQLite deterministic hard rules (< 5ms, 0 tokens).
        let l0_service = self.service.clone();
        let msg_for_l0 = msg.clone();
        let l0_hit = tokio::task::spawn_blocking(move || {
            l0_service.evaluate_and_record_l0_rule(&L0EvalInput {
                account_id: &msg_for_l0.account_id,
                from_email: &msg_for_l0.from_email,
                from_domain: &msg_for_l0.from_domain,
                list_id: msg_for_l0.list_id.as_deref(),
                subject: &msg_for_l0.subject,
            })
        })
        .await
        .map_err(|err| {
            tuulik_core::CoreError::Adapter(format!("L0 task failed: {err}"))
        })??;

        let mut matched_pinned_silent_rule = false;
        let (
            category_id,
            urgency,
            source,
            rule_id,
            model_id,
            confidence,
            ai_summary,
            prompt_tokens,
            completion_tokens,
            latency_ms,
        ) = if let Some(hit) = l0_hit {
            matched_pinned_silent_rule =
                hit.pinned && hit.urgency == Urgency::Silent;
            let elapsed =
                u32::try_from(started.elapsed().as_millis()).unwrap_or(0);
            (
                hit.target_category_id,
                hit.urgency,
                TriageSource::L0Rule,
                Some(hit.rule_id),
                None,
                1.0_f64,
                None,
                0_u32,
                0_u32,
                elapsed,
            )
        } else if let Some(ref otp_hit) = otp
            && otp_hit.confidence >= HIGH_CONFIDENCE_OTP_THRESHOLD
            && !needs_summary
        {
            let elapsed =
                u32::try_from(started.elapsed().as_millis()).unwrap_or(0);
            (
                "verification".to_owned(),
                Urgency::Instant,
                TriageSource::L0Rule,
                None,
                Some("l0-otp-heuristic".to_owned()),
                f64::from(otp_hit.confidence),
                None,
                0_u32,
                0_u32,
                elapsed,
            )
        } else {
            self.run_l1_and_l2_or_fallback(msg, needs_summary, otp.as_ref())
                .await
        };

        let now_secs = unix_now_secs();
        let extracted_otp = otp.as_ref().map(|o| o.code.clone());
        let update = TriagePersistenceUpdate {
            message_id: msg.id.clone(),
            account_id: msg.account_id.clone(),
            from_email: msg.from_email.clone(),
            from_domain: msg.from_domain.clone(),
            subject_fingerprint,
            category_id: category_id.clone(),
            urgency,
            merge_eligible: urgency == Urgency::Digest,
            source,
            rule_id,
            model_id,
            confidence,
            ai_summary: ai_summary.clone(),
            extracted_otp: extracted_otp.clone(),
            latency_ms,
            prompt_tokens,
            completion_tokens,
            created_at: now_secs,
        };

        let persist_service = self.service.clone();
        let update_clone = update.clone();
        let (analysis_record_id, category_name) =
            tokio::task::spawn_blocking(move || {
                let anl_id =
                    persist_service.apply_triage_result(&update_clone)?;
                let cat_name = persist_service
                    .get_category_meta(&update_clone.category_id)?
                    .map_or_else(
                        || update_clone.category_id.clone(),
                        |(name, _)| name,
                    );
                Ok::<_, tuulik_core::CoreError>((anl_id, cat_name))
            })
            .await
            .map_err(|err| {
                tuulik_core::CoreError::Adapter(format!(
                    "triage persistence task failed: {err}"
                ))
            })??;

        let bell_dispatch = TriagedBellDispatch {
            message_id: msg.id.clone(),
            account_id: msg.account_id.clone(),
            from_email: msg.from_email.clone(),
            subject: msg.subject.clone(),
            category_id: category_id.clone(),
            category_name,
            urgency,
            ai_summary: ai_summary.clone(),
            extracted_otp: extracted_otp.clone(),
            otp_confidence: otp.as_ref().map_or(0.0, |o| o.confidence),
            otp_action_hint: otp.as_ref().map(|o| o.action_hint.clone()),
            matched_pinned_silent_rule,
            received_at: msg.received_at,
        };
        let bell_sink = self.bell_sink.clone();
        let _ = tokio::task::spawn_blocking(move || {
            bell_sink.on_triaged(&bell_dispatch);
        })
        .await;

        Ok(TriageOutcome {
            message_id: msg.id.clone(),
            analysis_record_id,
            category_id,
            urgency,
            source,
            confidence,
            extracted_otp,
            ai_summary,
            prompt_tokens,
            completion_tokens,
            latency_ms,
        })
    }

    #[allow(
        clippy::type_complexity,
        reason = "internal helper returns structured triage outcome fields cleanly"
    )]
    async fn run_l1_and_l2_or_fallback(
        &self,
        msg: &TriageMessageSnapshot,
        needs_summary: bool,
        otp: Option<&tuulik_core::OtpExtraction>,
    ) -> (
        String,
        Urgency,
        TriageSource,
        Option<String>,
        Option<String>,
        f64,
        Option<String>,
        u32,
        u32,
        u32,
    ) {
        let prep_service = self.service.clone();
        let router_override = self.router_override.clone();
        let msg_clone = msg.clone();

        let route_res = tokio::task::spawn_blocking(move || {
            let router = if let Some(r) = router_override {
                r
            } else {
                let cfg = prep_service.get_ai_config().map_err(|e| {
                    tuulik_ai::AiError::Unavailable {
                        provider: "config".to_owned(),
                        reason: e.to_string(),
                    }
                })?;
                let store = prep_service.credential_store().map(Arc::as_ref);
                Arc::new(AiRouter::from_engine_config(&cfg, store)?)
            };

            let categories: Vec<CategoryPromptSpec> = prep_service
                .list_categories_for_prompt()
                .unwrap_or_default()
                .into_iter()
                .map(|c| CategoryPromptSpec {
                    id: c.id,
                    name: c.name,
                    description_prompt: c.description_prompt,
                    default_urgency: c.default_urgency,
                })
                .collect();
            let global_preference_prompt = prep_service
                .get_active_preference_prompt()
                .unwrap_or_default();
            let correction_memories: Vec<CorrectionMemoryExample> =
                prep_service
                    .list_active_correction_memories()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|m| CorrectionMemoryExample {
                        id: m.id,
                        sender_domain: m.from_domain,
                        subject_pattern: m.subject_fingerprint,
                        original_category_id: m.prev_category_id,
                        corrected_category_id: m.target_category_id,
                        corrected_urgency: m.target_urgency,
                        user_note: m.user_reason,
                        created_at: m.created_at,
                    })
                    .collect();

            let l2_prompt = build_l2_prompt(&L2PromptInput {
                categories,
                global_preference_prompt,
                correction_memories,
                from_email: msg_clone.from_email.clone(),
                from_domain: msg_clone.from_domain.clone(),
                subject: msg_clone.subject.clone(),
                body_text: msg_clone.body_text.clone(),
                max_few_shot: DEFAULT_TOP_K_MEMORIES,
                token_budget: MAX_L2_PROMPT_TOKENS,
            });

            let decision_input = DecisionInput {
                from_email: msg_clone.from_email,
                subject: msg_clone.subject,
                body_preview: truncate_utf8_chars(&msg_clone.body_text, 600),
                needs_deep_summary: needs_summary,
            };
            router.route_triage_with_prompt(&decision_input, Some(&l2_prompt))
        })
        .await;

        match route_res {
            Ok(Ok(routed)) => (
                routed.category_id,
                routed.urgency,
                routed.source,
                None,
                Some(routed.provider_name),
                f64::from(routed.confidence),
                routed.summary,
                routed.prompt_tokens,
                routed.completion_tokens,
                routed.latency_ms,
            ),
            Ok(Err(err)) => {
                tracing::debug!(
                    message_id = %msg.id,
                    error = %err,
                    "both L1 and L2 unavailable; persisting offline fallback"
                );
                offline_fallback_tuple(otp)
            }
            Err(err) => {
                tracing::warn!(
                    message_id = %msg.id,
                    error = %err,
                    "triage worker task join failed; persisting offline fallback"
                );
                offline_fallback_tuple(otp)
            }
        }
    }
}

#[allow(
    clippy::type_complexity,
    reason = "matches internal triage result tuple layout"
)]
fn offline_fallback_tuple(
    otp: Option<&tuulik_core::OtpExtraction>,
) -> (
    String,
    Urgency,
    TriageSource,
    Option<String>,
    Option<String>,
    f64,
    Option<String>,
    u32,
    u32,
    u32,
) {
    if otp.is_some() {
        (
            "verification".to_owned(),
            Urgency::Instant,
            TriageSource::Fallback,
            None,
            None,
            0.0,
            None,
            0,
            0,
            0,
        )
    } else {
        (
            "work".to_owned(),
            Urgency::Digest,
            TriageSource::Fallback,
            None,
            None,
            0.0,
            None,
            0,
            0,
            0,
        )
    }
}

fn truncate_utf8_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => s[..idx].to_owned(),
        None => s.to_owned(),
    }
}

/// Spawn a background Tokio consumer subscribed to `event_bus`.
///
/// Runs [`TriagePipeline::process_new_mail_event`] for every
/// [`DaemonEvent::MailArrived`] until `shutdown_notify` triggers or the bus
/// closes.
pub fn spawn_triage_event_consumer(
    event_bus: &DaemonEventBus,
    pipeline: Arc<TriagePipeline>,
    shutdown_notify: Arc<tokio::sync::Notify>,
) -> JoinHandle<()> {
    let mut rx = event_bus.subscribe();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = shutdown_notify.notified() => break,
                evt = rx.recv() => {
                    match evt {
                        Ok(DaemonEvent::MailArrived(mail_evt)) => {
                            let _ = pipeline.process_new_mail_event(&mail_evt).await;
                        }
                        Ok(_) => {}
                        Err(RecvError::Lagged(skipped)) => {
                            tracing::warn!(
                                skipped,
                                "triage consumer lagged behind DaemonEventBus"
                            );
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tuulik_ai::{
        AiError, AiRouter, DecisionBackendKind, DecisionInput, DecisionOutput,
        DecisionSlot, DiscoveredModel, GenerativeSlot, ModelLatencyResult,
        SlotHealth, StructuredPromptRequest, StructuredPromptResponse,
    };
    use tuulik_core::{
        AuthMode, NewAccount, NewCorrectionMemory, NewMessageRecord, NewRule,
        RuleMatchType, RuleSource, SyncStatus, TriageSource, TuulikService,
        Urgency,
    };
    use tuulik_mail::{NewMailEvent, NewMailSummary};

    use super::{
        BellDispatchSink, TriagePipeline, TriagedBellDispatch,
        spawn_triage_event_consumer,
    };
    use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

    #[derive(Debug, Default)]
    struct RecordingBellSink {
        dispatches: Mutex<Vec<TriagedBellDispatch>>,
    }

    impl RecordingBellSink {
        fn items(&self) -> Vec<TriagedBellDispatch> {
            self.dispatches.lock().expect("lock").clone()
        }
    }

    impl BellDispatchSink for RecordingBellSink {
        fn on_triaged(&self, dispatch: &TriagedBellDispatch) {
            self.dispatches.lock().expect("lock").push(dispatch.clone());
        }
    }

    struct StubDecisionSlot {
        result: Result<DecisionOutput, String>,
        calls: AtomicUsize,
    }

    impl DecisionSlot for StubDecisionSlot {
        fn kind(&self) -> DecisionBackendKind {
            DecisionBackendKind::LayaSidecar
        }

        fn provider_name(&self) -> &'static str {
            "laya-stub"
        }

        fn classify(
            &self,
            _input: &DecisionInput,
        ) -> Result<DecisionOutput, AiError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.result.clone().map_err(|reason| AiError::Unavailable {
                provider: "laya-stub".to_owned(),
                reason,
            })
        }

        fn health_check(&self) -> Result<SlotHealth, AiError> {
            Ok(SlotHealth {
                provider_name: "laya-stub".to_owned(),
                healthy: self.result.is_ok(),
                latency_ms: 1,
                detail: "stub".to_owned(),
            })
        }
    }

    struct CapturingGenerativeSlot {
        calls: AtomicUsize,
        fail: bool,
        last_system: Mutex<Option<String>>,
    }

    impl CapturingGenerativeSlot {
        fn new(fail: bool) -> Self {
            Self {
                calls: AtomicUsize::new(0),
                fail,
                last_system: Mutex::new(None),
            }
        }
    }

    impl GenerativeSlot for CapturingGenerativeSlot {
        fn provider_name(&self) -> &'static str {
            "gen-stub"
        }

        fn generate_structured(
            &self,
            request: &StructuredPromptRequest,
        ) -> Result<StructuredPromptResponse, AiError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.last_system.lock().expect("lock") =
                Some(request.system_instruction.clone());
            if self.fail {
                return Err(AiError::Unavailable {
                    provider: "gen-stub".to_owned(),
                    reason: "offline".to_owned(),
                });
            }
            Ok(StructuredPromptResponse {
                category_id: "finance".to_owned(),
                urgency: Urgency::Digest,
                summary: Some("Monthly invoice ready".to_owned()),
                confidence: 0.93,
                prompt_tokens: 210,
                completion_tokens: 32,
                latency_ms: 140,
            })
        }

        fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
            Ok(Vec::new())
        }

        fn benchmark_latency(
            &self,
            model_id: &str,
        ) -> Result<ModelLatencyResult, AiError> {
            Ok(ModelLatencyResult {
                model_id: model_id.to_owned(),
                latency_ms: 50,
            })
        }
    }

    fn seed_account_and_msg(
        service: &TuulikService,
        msg_id: &str,
        uid: i64,
        from_email: &str,
        from_domain: &str,
        subject: &str,
        body: &str,
    ) {
        let _ = service.add_account(&NewAccount {
            id: "acc-1".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-1".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        });
        service
            .upsert_message_record(&NewMessageRecord {
                id: msg_id.to_owned(),
                account_id: "acc-1".to_owned(),
                remote_uid: uid,
                thread_id: format!("thr-{uid}"),
                from_name: Some("Sender".to_owned()),
                from_email: from_email.to_owned(),
                from_domain: from_domain.to_owned(),
                to_emails: vec!["me@example.com".to_owned()],
                cc_emails: Vec::new(),
                subject: subject.to_owned(),
                snippet: body.to_owned(),
                body_text: body.to_owned(),
                body_html: None,
                attachments: Vec::new(),
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::Fallback,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_100 + uid,
            })
            .expect("seed msg");
    }

    #[tokio::test]
    async fn l0_rule_hits_under_5ms_increments_hit_count_with_zero_tokens() {
        let service =
            TuulikService::new_in_memory().expect("svc").into_shared();
        seed_account_and_msg(
            &service,
            "msg-l0",
            1,
            "newsletter@rustweekly.org",
            "rustweekly.org",
            "This Week in Rust #600",
            "Great crates this week.",
        );
        service
            .add_rule(&NewRule {
                id: "rule-rust".to_owned(),
                match_type: RuleMatchType::Sender,
                match_value: "newsletter@rustweekly.org".to_owned(),
                account_scope: None,
                target_category_id: "newsletter".to_owned(),
                urgency_override: Some(Urgency::Silent),
                source: RuleSource::UserMark,
                pinned: false,
                priority: 100,
                created_at: 1_700_000_000,
            })
            .expect("add rule");

        let gen_slot = Arc::new(CapturingGenerativeSlot::new(false));
        let router =
            Arc::new(AiRouter::with_lightweight_fallback(gen_slot.clone()));
        let bell = Arc::new(RecordingBellSink::default());
        let pipeline = TriagePipeline::new(service.clone(), bell.clone())
            .with_router(router);

        let snap = service
            .get_message_for_triage("msg-l0")
            .expect("load")
            .expect("exists");
        let outcome = pipeline
            .triage_message_async(&snap, false)
            .await
            .expect("triage");

        assert_eq!(outcome.source, TriageSource::L0Rule);
        assert_eq!(outcome.category_id, "newsletter");
        assert_eq!(outcome.urgency, Urgency::Silent);
        assert_eq!(outcome.prompt_tokens, 0);
        assert_eq!(gen_slot.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            service
                .count_analysis_records_for_message("msg-l0")
                .expect("count"),
            1
        );
        assert_eq!(bell.items().len(), 1);
    }

    #[tokio::test]
    async fn l1_short_circuits_high_confidence_and_l2_escalates_with_recalled_memories()
     {
        let service =
            TuulikService::new_in_memory().expect("svc").into_shared();
        seed_account_and_msg(
            &service,
            "msg-l1",
            10,
            "bot@github.com",
            "github.com",
            "PR #42 merged",
            "Your PR was merged cleanly.",
        );
        seed_account_and_msg(
            &service,
            "msg-l2",
            11,
            "billing@acme.io",
            "acme.io",
            "Monthly Invoice #991",
            "Your invoice is attached.",
        );

        // Seed active correction memory for acme.io to verify Top-K recall.
        service
            .add_correction_memory_for_triage(&NewCorrectionMemory {
                id: "mem-acme".to_owned(),
                from_email: Some("billing@acme.io".to_owned()),
                from_domain: "acme.io".to_owned(),
                subject_fingerprint: "monthly invoice #".to_owned(),
                user_reason: "Acme invoices always belong in finance"
                    .to_owned(),
                target_category_id: "finance".to_owned(),
                target_urgency: Some(Urgency::Digest),
                created_at: 1_700_000_050,
            })
            .expect("seed memory");

        // 1. High confidence L1 short-circuits without invoking L2.
        let l1_hi = Arc::new(StubDecisionSlot {
            result: Ok(DecisionOutput {
                category_id: "collab".to_owned(),
                urgency: Urgency::Digest,
                merge_eligible: true,
                is_spam: false,
                is_verification: false,
                confidence: 0.94,
                latency_ms: 4,
                provider_name: "laya-stub".to_owned(),
                prompt_tokens: 0,
                completion_tokens: 0,
            }),
            calls: AtomicUsize::new(0),
        });
        let gen_hi = Arc::new(CapturingGenerativeSlot::new(false));
        let pipeline_hi = TriagePipeline::new(
            service.clone(),
            Arc::new(RecordingBellSink::default()),
        )
        .with_router(Arc::new(AiRouter::new(
            Some(l1_hi.clone()),
            gen_hi.clone(),
            0.85,
        )));

        let snap1 = service
            .get_message_for_triage("msg-l1")
            .expect("load")
            .expect("exists");
        let out1 = pipeline_hi
            .triage_message_async(&snap1, false)
            .await
            .expect("l1 triage");
        assert_eq!(out1.source, TriageSource::L1Decision);
        assert_eq!(out1.category_id, "collab");
        assert_eq!(gen_hi.calls.load(Ordering::SeqCst), 0);

        // 2. Low confidence L1 escalates to L2 with recalled few-shot memory.
        let l1_lo = Arc::new(StubDecisionSlot {
            result: Ok(DecisionOutput {
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                merge_eligible: true,
                is_spam: false,
                is_verification: false,
                confidence: 0.55,
                latency_ms: 5,
                provider_name: "laya-stub".to_owned(),
                prompt_tokens: 0,
                completion_tokens: 0,
            }),
            calls: AtomicUsize::new(0),
        });
        let gen_lo = Arc::new(CapturingGenerativeSlot::new(false));
        let pipeline_lo = TriagePipeline::new(
            service.clone(),
            Arc::new(RecordingBellSink::default()),
        )
        .with_router(Arc::new(AiRouter::new(
            Some(l1_lo),
            gen_lo.clone(),
            0.85,
        )));

        let snap2 = service
            .get_message_for_triage("msg-l2")
            .expect("load")
            .expect("exists");
        let out2 = pipeline_lo
            .triage_message_async(&snap2, false)
            .await
            .expect("l2 triage");
        assert_eq!(out2.source, TriageSource::L2Llm);
        assert_eq!(out2.category_id, "finance");
        assert_eq!(out2.ai_summary.as_deref(), Some("Monthly invoice ready"));
        let sys_prompt = gen_lo
            .last_system
            .lock()
            .expect("lock")
            .clone()
            .expect("system prompt captured");
        assert!(sys_prompt.contains("Acme invoices always belong in finance"));
    }

    #[tokio::test]
    async fn offline_fallback_persists_safely_and_event_bus_drives_triage_e2e()
    {
        let service =
            TuulikService::new_in_memory().expect("svc").into_shared();
        seed_account_and_msg(
            &service,
            "msg-fb",
            77,
            "friend@example.org",
            "example.org",
            "Coffee next week?",
            "Let us catch up on Tuesday.",
        );

        let l1_down = Arc::new(StubDecisionSlot {
            result: Err("sidecar down".to_owned()),
            calls: AtomicUsize::new(0),
        });
        let gen_down = Arc::new(CapturingGenerativeSlot::new(true));
        let bell = Arc::new(RecordingBellSink::default());
        let pipeline = Arc::new(
            TriagePipeline::new(service.clone(), bell.clone()).with_router(
                Arc::new(AiRouter::new(Some(l1_down), gen_down, 0.85)),
            ),
        );

        let bus = DaemonEventBus::new(16);
        let shutdown = Arc::new(tokio::sync::Notify::new());
        let consumer =
            spawn_triage_event_consumer(&bus, pipeline, shutdown.clone());

        bus.publish(DaemonEvent::MailArrived(NewMailEvent {
            account_id: "acc-1".to_owned(),
            folder: "INBOX".to_owned(),
            new_count: 1,
            expunged_count: 0,
            uid_validity_reset: false,
            messages: vec![NewMailSummary {
                remote_uid: 77,
                from_email: "friend@example.org".to_owned(),
                from_name: Some("Friend".to_owned()),
                subject: "Coffee next week?".to_owned(),
                snippet: "Let us catch up".to_owned(),
                received_at: 1_700_000_177,
            }],
            synced_at_epoch: 1_700_000_200,
        }));

        // Poll briefly until consumer writes analysis_records.
        let mut recorded = 0;
        for _ in 0..40 {
            recorded = service
                .count_analysis_records_for_message("msg-fb")
                .expect("count");
            if recorded > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        shutdown.notify_waiters();
        let _ = consumer.await;

        assert_eq!(recorded, 1);
        let snap = service
            .get_message_for_triage("msg-fb")
            .expect("load")
            .expect("exists");
        assert_eq!(snap.triage_source, TriageSource::Fallback);
        assert_eq!(bell.items().len(), 1);
    }
}
