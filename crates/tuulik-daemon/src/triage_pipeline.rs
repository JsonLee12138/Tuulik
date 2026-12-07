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
use tokio::sync::watch;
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

use crate::acp_dispatcher::{AcpDispatchEvent, AcpDispatcher};

use crate::sync_runner::unix_now_secs;
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

/// Structured dispatch payload handed from the triage pipeline to the Wind
/// Chime notification scheduler (`JSO-385`).
#[derive(Clone, Debug, PartialEq)]
pub struct TriagedBellDispatch {
    pub message_id: String,
    pub account_id: String,
    pub account_email: Option<String>,
    pub from_email: String,
    pub reply_to_email: Option<String>,
    pub has_list_headers: bool,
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
    acp_dispatcher: Option<AcpDispatcher>,
}

impl fmt::Debug for TriagePipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TriagePipeline")
            .field("has_router_override", &self.router_override.is_some())
            .field("bell_sink", &self.bell_sink)
            .field("has_acp_dispatcher", &self.acp_dispatcher.is_some())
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
            acp_dispatcher: None,
        }
    }

    /// Override the [`AiRouter`] (used by deterministic integration tests).
    #[must_use]
    pub fn with_router(mut self, router: Arc<AiRouter>) -> Self {
        self.router_override = Some(router);
        self
    }

    /// Attach an [`AcpDispatcher`] to forward newly triaged message updates.
    #[must_use]
    pub fn with_acp_dispatcher(mut self, acp: AcpDispatcher) -> Self {
        self.acp_dispatcher = Some(acp);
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
            if event.expunged_count > 0 || event.uid_validity_reset {
                self.mark_event_consumed(event).await;
            }
            return Vec::new();
        }
        let service = self.service.clone();
        let account_id = event.account_id.clone();
        let folder = event.folder.clone();
        let messages = match tokio::task::spawn_blocking(move || {
            service.list_messages_for_triage_by_folder_uids(
                &account_id,
                &folder,
                &uids,
            )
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
        let is_backfill = event.is_backfill;
        for msg in &messages {
            match self
                .triage_message_async_with_options(msg, false, is_backfill)
                .await
            {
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
        self.mark_event_consumed(event).await;
        outcomes
    }

    async fn mark_event_consumed(&self, event: &NewMailEvent) {
        let service = self.service.clone();
        let account_id = event.account_id.clone();
        let folder = event.folder.clone();
        let max_created_at = event.synced_at_epoch;
        let res = tokio::task::spawn_blocking(move || {
            service.mark_mail_events_consumed_up_to(
                &account_id,
                &folder,
                max_created_at,
            )
        })
        .await;
        match res {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => {
                tracing::warn!(
                    account_id = %event.account_id,
                    error = %err,
                    "failed marking mail_events consumed_at"
                );
            }
            Err(err) => {
                tracing::warn!(
                    account_id = %event.account_id,
                    error = %err,
                    "mail_events consumed_at update task failed"
                );
            }
        }
    }

    /// Run the full 3-layer triage pipeline for a single message snapshot.
    pub async fn triage_message_async(
        &self,
        msg: &TriageMessageSnapshot,
        needs_summary: bool,
    ) -> Result<TriageOutcome, tuulik_core::CoreError> {
        self.triage_message_async_with_options(msg, needs_summary, false)
            .await
    }

    /// Run triage with explicit `is_backfill` flag: backfill & secondary
    /// folder pulls execute L0 rules + OTP persistence at zero AI cost and skip
    /// `BellRuntimeSink` OS notifications / digest enqueues.
    pub async fn triage_message_async_with_options(
        &self,
        msg: &TriageMessageSnapshot,
        needs_summary: bool,
        is_backfill: bool,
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
        } else if is_backfill {
            let elapsed =
                u32::try_from(started.elapsed().as_millis()).unwrap_or(0);
            (
                "work".to_owned(),
                Urgency::Digest,
                TriageSource::Fallback,
                None,
                None,
                0.0_f64,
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
        let need_category_name = !is_backfill;
        let (analysis_record_id, category_name) =
            tokio::task::spawn_blocking(move || {
                let anl_id =
                    persist_service.apply_triage_result(&update_clone)?;
                let cat_name = if need_category_name {
                    persist_service
                        .get_category_meta(&update_clone.category_id)?
                        .map_or(update_clone.category_id, |(name, _)| name)
                } else {
                    update_clone.category_id
                };
                Ok::<_, tuulik_core::CoreError>((anl_id, cat_name))
            })
            .await
            .map_err(|err| {
                tuulik_core::CoreError::Adapter(format!(
                    "triage persistence task failed: {err}"
                ))
            })??;

        if !is_backfill {
            if let Some(acp) = &self.acp_dispatcher {
                acp.try_enqueue(AcpDispatchEvent::MessageTriaged {
                    message_id: msg.id.clone(),
                    account_id: msg.account_id.clone(),
                    from_email: msg.from_email.clone(),
                    subject: msg.subject.clone(),
                    category_id: category_id.clone(),
                    category_name: category_name.clone(),
                    urgency,
                    ai_summary: ai_summary.clone(),
                    has_otp: extracted_otp.is_some(),
                    otp_code: extracted_otp.clone(),
                });
            }
            let bell_dispatch = TriagedBellDispatch {
                message_id: msg.id.clone(),
                account_id: msg.account_id.clone(),
                account_email: msg.account_email.clone(),
                from_email: msg.from_email.clone(),
                reply_to_email: msg.reply_to_email.clone(),
                has_list_headers: msg.list_id.is_some()
                    || msg.list_unsubscribe.is_some(),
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
        }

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
                let decision_secret = if let Some(cred_id) =
                    cfg.decision_slot.credential_id.as_deref()
                {
                    match prep_service.get_ai_credential_secret(cred_id) {
                        Ok(secret) => secret,
                        Err(err) => {
                            tracing::warn!(
                                credential_id = %cred_id,
                                error = %err,
                                "decision slot credential resolution failed; degrading to generative slot"
                            );
                            None
                        }
                    }
                } else {
                    None
                };
                let generative_secret = if let Some(cred_id) =
                    cfg.generative_slot.credential_id.as_deref()
                {
                    prep_service.get_ai_credential_secret(cred_id).map_err(
                        |err| {
                            tuulik_ai::AiError::InvalidConfig(format!(
                                "failed to load generative credential `{cred_id}`: {err}"
                            ))
                        },
                    )?
                } else {
                    None
                };
                Arc::new(AiRouter::from_engine_config_with_secrets(
                    &cfg,
                    decision_secret.as_ref(),
                    generative_secret.as_ref(),
                )?)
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
/// [`DaemonEvent::MailArrived`] until `shutdown_rx` signals `true` or the bus
/// closes.
pub fn spawn_triage_event_consumer(
    event_bus: &DaemonEventBus,
    pipeline: Arc<TriagePipeline>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let mut rx = event_bus.subscribe();
    tokio::spawn(async move {
        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            tokio::select! {
                biased;
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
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
