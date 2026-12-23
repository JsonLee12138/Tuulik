//! Periodic idle-window background distillation scheduler (`JSO-389`).
//!
//! Coordinates Daily (24h), Weekly (7d), and Monthly (30d) distillation passes
//! without overlapping runs, while also exposing synchronous `run_now_blocking`
//! for manual `run_distillation` IPC calls and graceful shutdown via
//! `tokio::sync::watch`.

use std::fmt::{self, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tokio::sync::watch;
use tracing::{debug, warn};
use tuulik_ai::{
    AiError, AiRouter, CancelToken, StructuredPromptRequest,
    sanitize_raw_generative_text,
};
use tuulik_core::{
    CoreError, DistillationRunSummaryDto, DistillationStatus, DistillationTier,
    GenerativeSlotProvider, MonthlyProfileContext, MonthlySynthesizedProfile,
    TuulikService,
};

/// Default background poll cadence for checking overdue distillation tiers.
pub const DEFAULT_DISTILL_POLL_INTERVAL: Duration = Duration::from_mins(1);

const SECONDS_PER_DAY: i64 = 86_400;

/// Injectable wall-clock abstraction enabling deterministic scheduler tests.
pub trait DistillationClock: Send + Sync + fmt::Debug {
    fn now_unix_secs(&self) -> i64;
}

/// System clock implementation backed by [`chrono::Utc::now`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemDistillationClock;

impl DistillationClock for SystemDistillationClock {
    fn now_unix_secs(&self) -> i64 {
        Utc::now().timestamp()
    }
}

/// Idle-window gate preventing heavy distillation during active foreground UI
/// interaction.
pub trait IdleWindowProbe: Send + Sync + fmt::Debug {
    fn is_idle(&self) -> bool;
}

/// Default probe used when the desktop shell has not signaled user busyness.
#[derive(Clone, Copy, Debug, Default)]
pub struct AlwaysIdleProbe;

impl IdleWindowProbe for AlwaysIdleProbe {
    fn is_idle(&self) -> bool {
        true
    }
}

/// Optional L2 AI synthesizer plugged into monthly distillation to summarize
/// user preferences into `user_profile_prompts` in the user's language.
pub trait MonthlyProfileSynthesizer: Send + Sync + fmt::Debug {
    fn synthesize(
        &self,
        ctx: &MonthlyProfileContext,
        locale: Option<&str>,
    ) -> Result<Option<MonthlySynthesizedProfile>, String>;
}

/// Live L2 synthesizer backed by the configured `GenerativeSlot` (`AiRouter`).
#[derive(Clone)]
pub struct LiveL2ProfileSynthesizer {
    service: Arc<TuulikService>,
}

impl fmt::Debug for LiveL2ProfileSynthesizer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveL2ProfileSynthesizer")
            .finish_non_exhaustive()
    }
}

impl LiveL2ProfileSynthesizer {
    /// Create a live L2 monthly profile synthesizer bound to [`TuulikService`].
    #[must_use]
    pub const fn new(service: Arc<TuulikService>) -> Self {
        Self { service }
    }
}

impl MonthlyProfileSynthesizer for LiveL2ProfileSynthesizer {
    fn synthesize(
        &self,
        ctx: &MonthlyProfileContext,
        locale: Option<&str>,
    ) -> Result<Option<MonthlySynthesizedProfile>, String> {
        let cfg = self.service.get_ai_config().map_err(|e| e.to_string())?;
        if cfg.generative_slot.provider != GenerativeSlotProvider::AiCli
            && cfg.generative_slot.model.trim().is_empty()
        {
            return Ok(None);
        }

        let decision_secret = cfg
            .decision_slot
            .credential_id
            .as_deref()
            .and_then(|cred_id| {
                self.service
                    .get_ai_credential_secret(cred_id)
                    .inspect_err(|err| {
                        warn!(
                            credential_id = %cred_id,
                            error = %err,
                            "decision slot secret unavailable during monthly synthesis"
                        );
                    })
                    .ok()
                    .flatten()
            });

        let generative_secret =
            match cfg.generative_slot.credential_id.as_deref() {
                Some(cred_id) => {
                    self.service.get_ai_credential_secret(cred_id).map_err(
                        |e| format!("generative credential `{cred_id}`: {e}"),
                    )?
                }
                None => None,
            };

        let router = match AiRouter::from_engine_config_with_secrets(
            &cfg,
            decision_secret.as_ref(),
            generative_secret.as_ref(),
        ) {
            Ok(router) => router,
            Err(AiError::Unavailable { .. }) => return Ok(None),
            Err(err) => return Err(err.to_string()),
        };

        let req = build_monthly_profile_synthesis_request(ctx, locale);
        match router.generate_raw_l2(&req, &CancelToken::new()) {
            Ok((raw, provider_label)) => {
                let cleaned = sanitize_raw_generative_text(&raw.raw_text);
                if cleaned.is_empty() {
                    return Ok(None);
                }
                let model = cfg.generative_slot.model.trim();
                let model_label = if model.is_empty() {
                    provider_label
                } else {
                    format!("{provider_label}:{model}")
                };
                Ok(Some(MonthlySynthesizedProfile {
                    prompt_text: cleaned,
                    model_label: Some(model_label),
                    expected_profile_version: ctx.previous_profile_version,
                }))
            }
            Err(AiError::Unavailable { .. }) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }
}

fn build_monthly_profile_synthesis_request(
    ctx: &MonthlyProfileContext,
    locale: Option<&str>,
) -> StructuredPromptRequest {
    let normalized = locale.map(str::trim).filter(|s| !s.is_empty());
    let is_zh =
        normalized.is_some_and(|l| l.to_ascii_lowercase().starts_with("zh"));

    let system_instruction = if is_zh {
        "你是用户的个人邮件偏好分析助手。请严格使用简体中文，根据以下 30 天邮件主题规律、人工纠偏记录与既有偏好画像，提炼一份简洁、可直接注入分类提示词的「内容与主题优先」用户偏好画像（不超过 450 tokens）。\n要求：\n1. 重点归纳按邮件正文主题/意图区分类别的规则，尤其是区分同一发件人发送的关键通知与营销推广，避免把域名或发件人一刀切归类。\n2. 若下方包含「User-Edited Baseline Profile（用户手动编辑基线）」，必须将其视为最高优先级：保留用户的明确规则与意图，仅在其基础上增量融合近 30 天的新趋势与最新人工纠偏。\n3. 仅输出简洁 Markdown 要点列表（- ...），禁止输出 JSON、代码块或开场白。".to_owned()
    } else if let Some(loc) = normalized.filter(|l| {
        !l.eq_ignore_ascii_case("en")
            && !l.to_ascii_lowercase().starts_with("en-")
    }) {
        format!(
            "You are a personal email preference analyst. Synthesize a concise, content-first user mail preference profile (<= 450 tokens) strictly in language locale `{loc}` based on the 30-day subject patterns, user corrections, and baseline profile below.\nRules:\n1. Prioritize content/topic/intent disambiguation (especially distinguishing critical alerts from promotions from the same sender) over blanket sender/domain rules.\n2. If a `User-Edited Baseline Profile` is present below, treat it as HIGHEST PRIORITY: preserve the user's explicit rules and intent, incrementally merging new 30-day patterns and corrections unless contradicted by newer explicit user corrections.\n3. Output clean Markdown bullet points only: no JSON, no markdown code fences, no preamble."
        )
    } else {
        "You are a personal email preference analyst. Synthesize a concise, content-first user mail preference profile (<= 450 tokens) strictly in English based on the 30-day subject patterns, user corrections, and baseline profile below.\nRules:\n1. Prioritize content/topic/intent disambiguation (especially distinguishing critical alerts from promotions from the same sender) over blanket sender/domain rules.\n2. If a `User-Edited Baseline Profile` is present below, treat it as HIGHEST PRIORITY: preserve the user's explicit rules and intent, incrementally merging new 30-day patterns and corrections unless contradicted by newer explicit user corrections.\n3. Output clean Markdown bullet points only: no JSON, no markdown code fences, no preamble.".to_owned()
    };

    let mut prompt = String::with_capacity(1024);
    let _ = writeln!(
        prompt,
        "30d summary: effective_messages={}, total_records={}, active_l0_rules={}",
        ctx.effective_messages, ctx.total_records, ctx.active_rules_count
    );

    if !ctx.category_stats.is_empty() {
        prompt.push_str("Categories:\n");
        for item in ctx.category_stats.iter().take(10) {
            let _ = writeln!(prompt, "- {}: {}", item.category_id, item.count);
        }
    }

    if !ctx.top_subject_patterns.is_empty() {
        prompt.push_str("Top subject patterns:\n");
        for pat in ctx.top_subject_patterns.iter().take(12) {
            let _ = writeln!(
                prompt,
                "- \"{}\" -> {} ({} msgs)",
                pat.subject_pattern, pat.category_id, pat.count
            );
        }
    }

    if !ctx.top_domains.is_empty() {
        prompt.push_str(
            "Top sender domains (secondary context only — do not over-generalize into domain-wide rules):\n",
        );
        for dom in ctx.top_domains.iter().take(10) {
            let _ = writeln!(
                prompt,
                "- {}: {} msgs (main category: {})",
                dom.sender_domain, dom.count, dom.top_category_id
            );
        }
    }

    if !ctx.correction_notes.is_empty() {
        prompt.push_str("User corrections:\n");
        for note in ctx.correction_notes.iter().take(8) {
            let from = note.from_category_id.as_deref().unwrap_or("unknown");
            let subj: String = note.subject_pattern.chars().take(80).collect();
            match note.user_note.as_deref() {
                Some(reason) => {
                    let short: String = reason.chars().take(120).collect();
                    let _ = writeln!(
                        prompt,
                        "- {} | subject=\"{}\" ({} -> {}): {}",
                        note.sender_domain,
                        subj,
                        from,
                        note.to_category_id,
                        short
                    );
                }
                None => {
                    let _ = writeln!(
                        prompt,
                        "- {} | subject=\"{}\" ({} -> {})",
                        note.sender_domain, subj, from, note.to_category_id
                    );
                }
            }
        }
    }

    if !ctx.repair_lessons.is_empty() {
        prompt.push_str(
            "Recent assistant A2UI repair lessons (avoid repeating):\n",
        );
        for lesson in ctx.repair_lessons.iter().take(8) {
            let short: String = lesson.chars().take(160).collect();
            let _ = writeln!(prompt, "- {short}");
        }
    }

    if let Some(prev) = ctx.previous_profile_prompt.as_deref() {
        let trimmed = prev.trim();
        if !trimmed.is_empty() {
            let full_baseline: String = trimmed.chars().take(4_000).collect();
            if ctx.previous_profile_is_manual {
                let _ = writeln!(
                    prompt,
                    "User-Edited Baseline Profile (HIGHEST PRIORITY — preserve user's manual rules and evolve incrementally):\n{full_baseline}"
                );
            } else {
                let _ = writeln!(
                    prompt,
                    "Previous Distilled Profile (evolve incrementally):\n{full_baseline}"
                );
            }
        }
    }

    StructuredPromptRequest {
        system_instruction,
        from_email: String::new(),
        subject: String::new(),
        body_preview: String::new(),
        max_output_tokens: None,
        pre_rendered_user_prompt: Some(prompt),
    }
}

/// Shared execution helper so background ticks, manual RPC runs, and
/// standalone IPC dispatch share identical L2 synthesis + fallback behavior.
pub(crate) fn run_distillation_with_synthesizer(
    service: &TuulikService,
    synthesizer: &dyn MonthlyProfileSynthesizer,
    tier: DistillationTier,
    current_hhmm: &str,
    now_secs: i64,
    locale: Option<&str>,
) -> Result<DistillationRunSummaryDto, CoreError> {
    let synthesized_profile = if tier == DistillationTier::Monthly {
        match service.collect_monthly_profile_context(now_secs)? {
            Some(ctx) => match synthesizer.synthesize(&ctx, locale) {
                Ok(profile) => profile,
                Err(err) => {
                    warn!(
                        error = %err,
                        "monthly L2 profile synthesis failed; degrading to localized local stats"
                    );
                    None
                }
            },
            None => None,
        }
    } else {
        None
    };

    service.run_distillation_with_options(
        tier,
        current_hhmm,
        now_secs,
        locale,
        synthesized_profile.as_ref(),
    )
}

/// Period configuration for Daily / Weekly / Monthly automatic distillation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DistillSchedulerConfig {
    pub daily_interval_secs: i64,
    pub weekly_interval_secs: i64,
    pub monthly_interval_secs: i64,
}

impl Default for DistillSchedulerConfig {
    fn default() -> Self {
        Self {
            daily_interval_secs: SECONDS_PER_DAY,
            weekly_interval_secs: 7 * SECONDS_PER_DAY,
            monthly_interval_secs: 30 * SECONDS_PER_DAY,
        }
    }
}

struct OverlapGuard<'a> {
    flag: &'a AtomicBool,
}

impl Drop for OverlapGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

/// Cloneable coordinator shared between the background timer loop and IPC
/// `run_distillation` requests to serialize distillation runs safely.
#[derive(Clone)]
pub struct DistillSchedulerHandle {
    service: Arc<TuulikService>,
    clock: Arc<dyn DistillationClock>,
    idle_probe: Arc<dyn IdleWindowProbe>,
    synthesizer: Arc<dyn MonthlyProfileSynthesizer>,
    config: DistillSchedulerConfig,
    in_flight: Arc<AtomicBool>,
}

impl fmt::Debug for DistillSchedulerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DistillSchedulerHandle")
            .field("config", &self.config)
            .field("in_flight", &self.in_flight.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl DistillSchedulerHandle {
    /// Construct a scheduler coordinator using system clock and idle defaults.
    pub fn new(service: Arc<TuulikService>) -> Self {
        let synthesizer =
            Arc::new(LiveL2ProfileSynthesizer::new(service.clone()));
        Self {
            service,
            clock: Arc::new(SystemDistillationClock),
            idle_probe: Arc::new(AlwaysIdleProbe),
            synthesizer,
            config: DistillSchedulerConfig::default(),
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Construct a scheduler coordinator with custom clock, idle probe, and
    /// interval configuration.
    pub fn with_dependencies(
        service: Arc<TuulikService>,
        clock: Arc<dyn DistillationClock>,
        idle_probe: Arc<dyn IdleWindowProbe>,
        config: DistillSchedulerConfig,
    ) -> Self {
        let synthesizer =
            Arc::new(LiveL2ProfileSynthesizer::new(service.clone()));
        Self {
            service,
            clock,
            idle_probe,
            synthesizer,
            config,
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Override the monthly L2 profile synthesizer (primarily for tests).
    #[must_use]
    pub fn with_synthesizer(
        mut self,
        synthesizer: Arc<dyn MonthlyProfileSynthesizer>,
    ) -> Self {
        self.synthesizer = synthesizer;
        self
    }

    /// Return whether a distillation pass is currently executing.
    pub fn is_running(&self) -> bool {
        self.in_flight.load(Ordering::Acquire)
    }

    /// Execute one manual or scheduled distillation run synchronously under the
    /// non-overlapping mutex guard.
    pub fn run_now_blocking(
        &self,
        tier: DistillationTier,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        self.run_now_with_locale(tier, None)
    }

    /// Execute one manual distillation run with an optional UI locale hint.
    pub fn run_now_with_locale(
        &self,
        tier: DistillationTier,
        locale: Option<&str>,
    ) -> Result<DistillationRunSummaryDto, CoreError> {
        let _guard = self.try_acquire_overlap_guard()?;
        let now_secs = self.clock.now_unix_secs();
        let hhmm = Local::now().format("%H:%M").to_string();
        run_distillation_with_synthesizer(
            &self.service,
            self.synthesizer.as_ref(),
            tier,
            &hhmm,
            now_secs,
            locale,
        )
    }

    /// Evaluate all three tiers (`daily`, `weekly`, `monthly`) and run any
    /// overdue tier when the daemon is currently in an idle window.
    pub fn tick_once(&self) -> Vec<DistillationRunSummaryDto> {
        if !self.idle_probe.is_idle() || self.is_running() {
            return Vec::new();
        }

        let recent = match self.service.list_distillation_runs(Some(100)) {
            Ok(res) => res.runs,
            Err(err) => {
                warn!("distill scheduler failed to list recent runs: {err}");
                return Vec::new();
            }
        };

        let now_secs = self.clock.now_unix_secs();
        let mut executed = Vec::new();

        for (tier, interval_secs) in [
            (DistillationTier::Daily, self.config.daily_interval_secs),
            (DistillationTier::Weekly, self.config.weekly_interval_secs),
            (DistillationTier::Monthly, self.config.monthly_interval_secs),
        ] {
            if is_tier_overdue(&recent, tier, interval_secs, now_secs) {
                match self.run_now_blocking(tier) {
                    Ok(summary) => executed.push(summary),
                    Err(err) => {
                        debug!(
                            tier = tier.as_str(),
                            "scheduled distillation skipped or failed: {err}"
                        );
                    }
                }
            }
        }

        executed
    }

    pub(crate) fn try_acquire_overlap_guard(
        &self,
    ) -> Result<impl Drop + '_, CoreError> {
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(CoreError::Adapter(
                "distillation run already in progress".to_owned(),
            ));
        }
        Ok(OverlapGuard {
            flag: &self.in_flight,
        })
    }
}

/// Spawn the background distillation loop that wakes every `poll_interval` and
/// stops cleanly when `shutdown` flips to `true` or closes.
pub fn spawn_distill_scheduler_loop(
    handle: DistillSchedulerHandle,
    poll_interval: Duration,
    mut shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let cadence = poll_interval.max(Duration::from_millis(25));
        loop {
            if *shutdown.borrow() {
                break;
            }
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                () = tokio::time::sleep(cadence) => {
                    if *shutdown.borrow() {
                        break;
                    }
                    let task_handle = handle.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = task_handle.tick_once();
                    })
                    .await;
                }
            }
        }
    })
}

fn is_tier_overdue(
    runs: &[DistillationRunSummaryDto],
    tier: DistillationTier,
    interval_secs: i64,
    now_secs: i64,
) -> bool {
    let last_completed_ts = runs
        .iter()
        .filter(|r| {
            r.tier == tier
                && r.status == DistillationStatus::Completed
                && r.rolled_back_at.is_none()
        })
        .filter_map(|r| parse_rfc3339_unix_secs(&r.created_at))
        .max();

    match last_completed_ts {
        None => true,
        Some(prev) => now_secs.saturating_sub(prev) >= interval_secs.max(1),
    }
}

fn parse_rfc3339_unix_secs(raw: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.timestamp())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use tuulik_core::{
        AuthMode, MessageBehaviorAction, NewAccount, NewMessageRecord,
        RecordMessageBehaviorRequest, RichAnalysisRecord, SyncStatus,
        TriageSource, Urgency,
    };

    use super::*;

    #[derive(Debug)]
    struct FixedClock(i64);

    impl DistillationClock for FixedClock {
        fn now_unix_secs(&self) -> i64 {
            self.0
        }
    }

    #[derive(Debug)]
    struct MockSynthesizer {
        seen_locales: Mutex<Vec<Option<String>>>,
        calls: AtomicUsize,
        result: Mutex<Result<Option<MonthlySynthesizedProfile>, String>>,
    }

    impl MockSynthesizer {
        fn returning(
            res: Result<Option<MonthlySynthesizedProfile>, String>,
        ) -> Self {
            Self {
                seen_locales: Mutex::new(Vec::new()),
                calls: AtomicUsize::new(0),
                result: Mutex::new(res),
            }
        }
    }

    impl MonthlyProfileSynthesizer for MockSynthesizer {
        fn synthesize(
            &self,
            _ctx: &MonthlyProfileContext,
            locale: Option<&str>,
        ) -> Result<Option<MonthlySynthesizedProfile>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.seen_locales
                .lock()
                .expect("lock")
                .push(locale.map(str::to_owned));
            self.result.lock().expect("lock").clone()
        }
    }

    fn seed_analysis_messages(
        service: &TuulikService,
        count: usize,
        now_secs: i64,
    ) {
        service
            .add_account(&NewAccount {
                id: "acc-synth".to_owned(),
                email: "me@work.example".to_owned(),
                display_name: "Synth".to_owned(),
                provider_id: "custom".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "cred-synth".to_owned(),
                imap_host: "imap.work.example".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.work.example".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: now_secs - 86_400,
            })
            .expect("seed account");

        for idx in 0..count {
            let msg_id = format!("m-synth-{idx}");
            let ts = now_secs - i64::try_from(idx).unwrap_or(0) * 60;
            let from = format!("sender{}@work.example", idx % 4);
            service
                .upsert_message_record(&NewMessageRecord {
                    id: msg_id.clone(),
                    account_id: "acc-synth".to_owned(),
                    remote_uid: 100 + i64::try_from(idx).unwrap_or(0),
                    thread_id: format!("thr-{msg_id}"),
                    rfc_message_id: None,
                    reply_to_email: None,
                    in_reply_to: None,
                    references_header: None,
                    from_name: None,
                    from_email: from.clone(),
                    from_domain: "work.example".to_owned(),
                    to_emails: vec!["me@work.example".to_owned()],
                    cc_emails: Vec::new(),
                    subject: format!("Weekly report {idx}"),
                    snippet: format!("Weekly report {idx}"),
                    body_text: "body".to_owned(),
                    body_html: None,
                    attachments: Vec::new(),
                    list_id: None,
                    list_unsubscribe: None,
                    list_unsub_post: None,
                    folder_role: None,
                    remote_msg_id: None,
                    body_truncated: false,
                    category_id: "work".to_owned(),
                    urgency: Urgency::Digest,
                    triage_source: TriageSource::L2Llm,
                    is_read: false,
                    is_starred: false,
                    received_at: ts,
                })
                .expect("upsert msg");

            service
                .record_analysis_entry(&RichAnalysisRecord {
                    id: format!("ar-synth-{idx}"),
                    message_id: msg_id.clone(),
                    account_id: "acc-synth".to_owned(),
                    from_email: from,
                    from_domain: "work.example".to_owned(),
                    list_id: None,
                    subject_fingerprint: format!("weekly report {idx}"),
                    source: TriageSource::L2Llm,
                    rule_id: None,
                    model_id: Some("gpt-4.1-mini".to_owned()),
                    predicted_category: "work".to_owned(),
                    predicted_urgency: Urgency::Digest,
                    confidence: 0.91,
                    was_corrected: false,
                    corrected_category: None,
                    corrected_urgency: None,
                    latency_ms: 120,
                    prompt_tokens: 100,
                    completion_tokens: 20,
                    opened_at: None,
                    cleaned_at: None,
                    created_at: ts,
                })
                .expect("seed analysis");
            let _ = service.record_message_behavior(
                &RecordMessageBehaviorRequest {
                    message_id: msg_id,
                    action: MessageBehaviorAction::Opened,
                },
            );
        }
    }

    #[test]
    fn monthly_distillation_uses_ai_synthesizer_in_user_locale_and_falls_back_gracefully()
     {
        let now = 1_780_000_000_i64;
        let svc = TuulikService::new_in_memory()
            .expect("service")
            .into_shared();
        seed_analysis_messages(&svc, 35, now);

        let synth = Arc::new(MockSynthesizer::returning(Ok(Some(
            MonthlySynthesizedProfile {
                prompt_text: "- 优先保留来自 work.example 的工作周报为摘要。\n- 低频营销邮件保持静默。".to_owned(),
                model_label: Some("openai:gpt-4.1-mini".to_owned()),
                expected_profile_version: None,
            },
        ))));
        let handle = DistillSchedulerHandle::with_dependencies(
            svc.clone(),
            Arc::new(FixedClock(now)),
            Arc::new(AlwaysIdleProbe),
            DistillSchedulerConfig::default(),
        )
        .with_synthesizer(synth.clone());

        let summary = handle
            .run_now_with_locale(DistillationTier::Monthly, Some("zh-CN"))
            .expect("monthly run");
        assert_eq!(synth.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            synth.seen_locales.lock().expect("lock").as_slice(),
            &[Some("zh-CN".to_owned())]
        );
        assert!(summary.summary.contains("月蒸馏"));
        assert!(summary.summary.contains("AI"));
        assert!(summary.summary.contains("openai:gpt-4.1-mini"));

        let active = svc
            .get_active_user_profile()
            .expect("get profile")
            .expect("profile exists");
        assert!(active.prompt_text.contains("work.example"));
        assert!(active.prompt_text.contains("工作周报"));

        // Synthesizer failure degrades cleanly to localized local-stats fallback.
        let failing_synth = Arc::new(MockSynthesizer::returning(Err(
            "upstream timeout".to_owned(),
        )));
        let fallback_handle = DistillSchedulerHandle::with_dependencies(
            svc.clone(),
            Arc::new(FixedClock(now + 60)),
            Arc::new(AlwaysIdleProbe),
            DistillSchedulerConfig::default(),
        )
        .with_synthesizer(failing_synth.clone());
        let fallback = fallback_handle
            .run_now_with_locale(DistillationTier::Monthly, Some("zh-CN"))
            .expect("fallback succeeds");
        assert_eq!(failing_synth.calls.load(Ordering::SeqCst), 1);
        assert!(fallback.summary.contains("月蒸馏"));
        assert!(fallback.summary.contains("本地统计用户画像"));
        let fallback_profile = svc
            .get_active_user_profile()
            .expect("get profile")
            .expect("profile exists");
        assert!(fallback_profile.prompt_text.contains("月度邮件偏好画像"));
    }

    #[test]
    fn monthly_distillation_skips_synthesizer_during_cold_start() {
        let now = 1_780_000_000_i64;
        let svc = TuulikService::new_in_memory()
            .expect("service")
            .into_shared();
        seed_analysis_messages(&svc, 10, now);

        let synth = Arc::new(MockSynthesizer::returning(Ok(Some(
            MonthlySynthesizedProfile {
                prompt_text: "should never be called".to_owned(),
                model_label: Some("openai:gpt-4.1-mini".to_owned()),
                expected_profile_version: None,
            },
        ))));
        let handle = DistillSchedulerHandle::with_dependencies(
            svc,
            Arc::new(FixedClock(now)),
            Arc::new(AlwaysIdleProbe),
            DistillSchedulerConfig::default(),
        )
        .with_synthesizer(synth.clone());

        let summary = handle
            .run_now_with_locale(DistillationTier::Monthly, Some("zh-CN"))
            .expect("cold-start run");
        assert_eq!(synth.calls.load(Ordering::SeqCst), 0);
        assert!(summary.summary.contains("冷启动跳过"));
    }

    #[test]
    fn build_monthly_profile_synthesis_request_includes_full_manual_baseline_and_subject_patterns()
     {
        use tuulik_core::{
            MonthlyCategoryStat, MonthlyCorrectionNote, MonthlyDomainStat,
            MonthlySubjectStat,
        };

        let tail_marker = "CUSTOM_RULE_END_MARKER_MUST_NOT_BE_TRUNCATED";
        let manual_baseline = format!(
            "- Rule prefix: {}\n- Keep: {tail_marker}",
            "detail ".repeat(140)
        );
        assert!(manual_baseline.chars().count() > 600);

        let ctx = MonthlyProfileContext {
            effective_messages: 42,
            total_records: 42,
            category_stats: vec![MonthlyCategoryStat {
                category_id: "finance".to_owned(),
                count: 15,
            }],
            top_domains: vec![MonthlyDomainStat {
                sender_domain: "bank.example".to_owned(),
                count: 12,
                top_category_id: "finance".to_owned(),
            }],
            top_subject_patterns: vec![MonthlySubjectStat {
                subject_pattern: "monthly statement".to_owned(),
                category_id: "finance".to_owned(),
                count: 9,
            }],
            correction_notes: vec![MonthlyCorrectionNote {
                sender_domain: "bank.example".to_owned(),
                subject_pattern: "weekend cashback offer".to_owned(),
                from_category_id: Some("finance".to_owned()),
                to_category_id: "promo".to_owned(),
                user_note: Some(
                    "Bank promos go to promo, not finance".to_owned(),
                ),
            }],
            repair_lessons: vec![
                "[Html] Do not emit Html component; use Markdown Text instead."
                    .to_owned(),
            ],
            active_rules_count: 2,
            previous_profile_prompt: Some(manual_baseline),
            previous_profile_version: Some(3),
            previous_profile_is_manual: true,
        };

        let req = build_monthly_profile_synthesis_request(&ctx, Some("en-US"));
        let user_prompt = req.pre_rendered_user_prompt.expect("pre-rendered");
        assert!(
            user_prompt
                .contains("User-Edited Baseline Profile (HIGHEST PRIORITY")
        );
        assert!(user_prompt.contains(tail_marker));
        assert!(
            user_prompt.contains("\"monthly statement\" -> finance (9 msgs)")
        );
        assert!(user_prompt.contains("subject=\"weekend cashback offer\""));
        assert!(user_prompt.contains("Bank promos go to promo, not finance"));
        assert!(user_prompt.contains(
            "[Html] Do not emit Html component; use Markdown Text instead."
        ));
    }

    #[derive(Debug)]
    struct ToggleIdleProbe(std::sync::atomic::AtomicBool);

    impl IdleWindowProbe for ToggleIdleProbe {
        fn is_idle(&self) -> bool {
            self.0.load(Ordering::Acquire)
        }
    }

    #[tokio::test]
    async fn distill_scheduler_respects_idle_window_tiers_and_graceful_shutdown()
     {
        let svc = TuulikService::new_in_memory()
            .expect("service")
            .into_shared();
        let now = 1_780_000_000_i64;
        let probe = Arc::new(ToggleIdleProbe(
            std::sync::atomic::AtomicBool::new(false),
        ));
        let clock = Arc::new(FixedClock(now));
        let handle = DistillSchedulerHandle::with_dependencies(
            svc.clone(),
            clock,
            probe.clone(),
            DistillSchedulerConfig::default(),
        );

        // Non-idle skips all ticks.
        assert!(handle.tick_once().is_empty());

        // Switching idle -> true runs overdue Daily, Weekly, and Monthly tiers.
        probe.0.store(true, Ordering::Release);
        let ran = handle.tick_once();
        assert_eq!(ran.len(), 3);

        // Subsequent immediate tick with identical clock skips already-satisfied
        // tiers.
        assert!(handle.tick_once().is_empty());

        // Background loop obeys watch::Receiver graceful shutdown promptly.
        let (tx, rx) = watch::channel(false);
        let join =
            spawn_distill_scheduler_loop(handle, Duration::from_mins(1), rx);
        let _ = tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), join)
            .await
            .expect("scheduler loop exits promptly")
            .expect("join ok");
    }
}
