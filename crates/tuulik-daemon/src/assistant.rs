//! Bottom-right AI assistant runtime in `tuulik-daemon`.
//!
//! Orchestrates:
//! - `OpenBot` 4-layer prompt context with mandatory `[[OTP:<messageId>]]` redaction
//! - Streaming turns backed by Settings **AI Engine (`GenerativeSlot`)** via `ai-dock`
//! - Guaranteed terminal `Done`/`Error` event emission & `SQLite` persistence
//! - Cooperative cancellation via `CancelToken`
//! - Controlled A2UI v1.0 surface extraction & L2/L3 action execution

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tuulik_ai::{
    AssistantBackendConfig, AssistantMcpServer, AssistantTurnInput,
    AssistantTurnOutput, CancelToken, run_assistant_turn_async,
};
use tuulik_core::{
    ApprovalReviewTrigger, AssistantBlockDto, AssistantContextInput,
    AssistantContextSnapshotDto, AssistantMessageRole, AssistantStreamEventDto,
    AssistantStreamEventKind, AssistantToolStatus, AssistantTurnStatus,
    CoreError, CreateAssistantThreadRequest, ExecuteAssistantA2uiActionRequest,
    ExecuteAssistantA2uiActionResponseDto, GetThreadMessagesRequest,
    McpAccessMode, SendAssistantMessageRequest,
    SendAssistantMessageResponseDto, ThreadMessageDirection, TuulikService,
    build_assistant_context_prompt, extract_and_validate_a2ui_blocks,
    redact_otp_in_text, validate_a2ui_messages,
};
use uuid::Uuid;

use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

/// Format connected accounts with explicit `[accountId: ...]` identifiers so
/// assistant prompts and `ActionConfirm` cards target the right account.
pub fn format_assistant_accounts_summary(
    accounts: &[tuulik_core::AccountSummaryDto],
) -> Vec<String> {
    accounts
        .iter()
        .map(|a| {
            format!("{} [accountId: {}] ({})", a.email, a.id, a.provider_id)
        })
        .collect()
}

/// Pluggable async runner for one assistant turn (production uses `ai-dock`;
/// deterministic tests inject a stub emitter).
pub trait AssistantTurnRunner: Send + Sync {
    fn run_turn<'a>(
        &'a self,
        backend: &'a AssistantBackendConfig,
        input: AssistantTurnInput,
        cancel: CancelToken,
        on_event: Arc<dyn Fn(AssistantStreamEventKind) + Send + Sync>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<AssistantTurnOutput, String>>
                + Send
                + 'a,
        >,
    >;
}

/// Default production runner backed by `tuulik_ai::run_assistant_turn_async`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AiDockAssistantTurnRunner;

impl AssistantTurnRunner for AiDockAssistantTurnRunner {
    fn run_turn<'a>(
        &'a self,
        backend: &'a AssistantBackendConfig,
        input: AssistantTurnInput,
        cancel: CancelToken,
        on_event: Arc<dyn Fn(AssistantStreamEventKind) + Send + Sync>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<AssistantTurnOutput, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            run_assistant_turn_async(backend, input, &cancel, move |ev| {
                on_event(ev);
            })
            .await
            .map_err(|err| err.to_string())
        })
    }
}

/// Stateful assistant coordinator owned by `DaemonServer` / `IpcDispatcher`.
pub struct AssistantRuntime {
    service: Arc<TuulikService>,
    event_bus: DaemonEventBus,
    active_runs: Arc<Mutex<HashMap<String, CancelToken>>>,
    runner: Arc<dyn AssistantTurnRunner>,
    mcp_server: Option<AssistantMcpServer>,
}

impl std::fmt::Debug for AssistantRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssistantRuntime")
            .field("has_mcp_server", &self.mcp_server.is_some())
            .finish_non_exhaustive()
    }
}

impl AssistantRuntime {
    #[must_use]
    pub fn new(service: Arc<TuulikService>, event_bus: DaemonEventBus) -> Self {
        Self {
            service,
            event_bus,
            active_runs: Arc::new(Mutex::new(HashMap::new())),
            runner: Arc::new(AiDockAssistantTurnRunner),
            mcp_server: None,
        }
    }

    #[must_use]
    pub fn with_runner(mut self, runner: Arc<dyn AssistantTurnRunner>) -> Self {
        self.runner = runner;
        self
    }

    #[must_use]
    pub fn with_mcp_server(mut self, mcp: Option<AssistantMcpServer>) -> Self {
        self.mcp_server = mcp;
        self
    }

    /// Resolve Settings **AI Engine (`GenerativeSlot`)** into an
    /// [`AssistantBackendConfig`], failing cleanly when unconfigured.
    fn resolve_backend(&self) -> Result<AssistantBackendConfig, CoreError> {
        use tuulik_ai::{DirectApiConfig, DirectApiProtocol};
        use tuulik_core::GenerativeSlotProvider;
        let cfg = self.service.get_ai_config()?;
        let slot_cfg = &cfg.generative_slot;
        match slot_cfg.provider {
            GenerativeSlotProvider::OpenAi
            | GenerativeSlotProvider::Anthropic
            | GenerativeSlotProvider::OpenAiCompatible
            | GenerativeSlotProvider::Ollama
            | GenerativeSlotProvider::LocalLlm => {
                let proto = match slot_cfg.provider {
                    GenerativeSlotProvider::OpenAi => DirectApiProtocol::OpenAi,
                    GenerativeSlotProvider::Anthropic => {
                        DirectApiProtocol::Anthropic
                    }
                    GenerativeSlotProvider::OpenAiCompatible => {
                        DirectApiProtocol::OpenAiCompatible
                    }
                    GenerativeSlotProvider::Ollama => DirectApiProtocol::Ollama,
                    GenerativeSlotProvider::LocalLlm => {
                        DirectApiProtocol::LocalLlm
                    }
                    GenerativeSlotProvider::AiCli => unreachable!(),
                };
                if slot_cfg.endpoint.trim().is_empty()
                    || slot_cfg.model.trim().is_empty()
                {
                    return Err(CoreError::InvalidInput(
                        "AI 引擎尚未配置接口地址或模型，请先前往 AI 引擎设置完成配置"
                            .to_owned(),
                    ));
                }
                let secret = slot_cfg
                    .credential_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .and_then(|cid| {
                        self.service
                            .get_ai_credential_secret(cid)
                            .ok()
                            .flatten()
                    });
                let key =
                    secret.map_or_else(String::new, |s| s.expose().to_owned());
                if !matches!(
                    proto,
                    DirectApiProtocol::Ollama | DirectApiProtocol::LocalLlm
                ) && key.trim().is_empty()
                {
                    return Err(CoreError::Credential(
                        "AI 引擎缺少 API Key，请先前往 AI 引擎设置完成配置"
                            .to_owned(),
                    ));
                }
                let direct_cfg = DirectApiConfig::new(
                    proto,
                    slot_cfg.endpoint.clone(),
                    slot_cfg.model.clone(),
                    key,
                )
                .map_err(|err| CoreError::InvalidInput(err.to_string()))?;
                Ok(AssistantBackendConfig::DirectApi(direct_cfg))
            }
            GenerativeSlotProvider::AiCli => {
                let tool = tuulik_ai::AiCliTool::from_core_preset(
                    slot_cfg.cli_preset.as_ref(),
                );
                Ok(AssistantBackendConfig::Cli(tuulik_ai::AiCliConfig {
                    tool,
                    binary_override: slot_cfg.cli_command.clone(),
                    model_id: (!slot_cfg.model.trim().is_empty())
                        .then(|| slot_cfg.model.clone()),
                    extra_args: slot_cfg.cli_extra_args.clone(),
                }))
            }
        }
    }

    fn build_redacted_context(
        &self,
        snapshot: Option<&AssistantContextSnapshotDto>,
    ) -> Option<String> {
        let snap = snapshot?;
        if let Some(msg_id) =
            snap.message_id.as_deref().filter(|s| !s.trim().is_empty())
        {
            if let Ok(thread) =
                self.service.get_thread_messages(&GetThreadMessagesRequest {
                    message_id: Some(msg_id.to_owned()),
                    thread_id: snap.thread_id.clone(),
                    include_trashed_or_spam: false,
                })
            {
                let mut parts = Vec::new();
                for item in thread.messages.iter().rev().take(6).rev() {
                    let placeholder = format!("[[OTP:{}]]", item.id);
                    let stored_otp = self
                        .service
                        .get_message_otp_secret(&item.id)
                        .ok()
                        .flatten();
                    let (red_subj, _) = redact_otp_in_text(
                        &item.subject,
                        stored_otp.as_deref().map(String::as_str),
                        &placeholder,
                        &item.subject,
                        &item.body_text,
                    );
                    let (red_body, _) = redact_otp_in_text(
                        &item.body_text,
                        stored_otp.as_deref().map(String::as_str),
                        &placeholder,
                        &item.subject,
                        &item.body_text,
                    );
                    let clipped: String =
                        red_body.chars().take(1_200).collect();
                    let dir_label = match item.direction {
                        ThreadMessageDirection::Inbound => "inbound",
                        ThreadMessageDirection::Outbound => "outbound",
                    };
                    parts.push(format!(
                        "[{}] {} <{}>\nSubject: {}\n{}",
                        dir_label,
                        item.from_name.as_deref().unwrap_or(""),
                        item.from_email,
                        red_subj,
                        clipped
                    ));
                }
                if !parts.is_empty() {
                    return Some(parts.join("\n---\n"));
                }
            }
            if let Ok(detail) = self.service.get_message_detail(msg_id) {
                let placeholder = format!("[[OTP:{}]]", detail.id);
                let stored_otp = self
                    .service
                    .get_message_otp_secret(&detail.id)
                    .ok()
                    .flatten();
                let (red_subj, _) = redact_otp_in_text(
                    &detail.subject,
                    stored_otp.as_deref().map(String::as_str),
                    &placeholder,
                    &detail.subject,
                    &detail.body_text,
                );
                let (red_body, _) = redact_otp_in_text(
                    &detail.body_text,
                    stored_otp.as_deref().map(String::as_str),
                    &placeholder,
                    &detail.subject,
                    &detail.body_text,
                );
                let clipped: String = red_body.chars().take(1_500).collect();
                return Some(format!(
                    "From: {} <{}>\nSubject: {}\n{}",
                    detail.from_name.as_deref().unwrap_or(""),
                    detail.from_email,
                    red_subj,
                    clipped
                ));
            }
        }
        None
    }

    /// Start an asynchronous streaming assistant turn.
    ///
    /// Guarantees that even if backend resolution fails, the persisted
    /// assistant message transitions to `status = "error"` (never left
    /// dangling as `"running"`).
    pub fn send_assistant_message(
        &self,
        req: &SendAssistantMessageRequest,
    ) -> Result<SendAssistantMessageResponseDto, CoreError> {
        let prompt = req.prompt.trim();
        if prompt.is_empty() {
            return Err(CoreError::InvalidInput(
                "assistant prompt must not be empty".to_owned(),
            ));
        }

        let thread_id = if let Some(tid) = req
            .thread_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tid.to_owned()
        } else {
            let title: String = prompt.chars().take(40).collect();
            let created = self.service.create_assistant_thread(
                &CreateAssistantThreadRequest {
                    title: Some(title),
                    bound_message_id: req
                        .context_snapshot
                        .as_ref()
                        .and_then(|s| s.message_id.clone()),
                    bound_thread_id: req
                        .context_snapshot
                        .as_ref()
                        .and_then(|s| s.thread_id.clone()),
                },
            )?;
            created.id
        };

        let existing_history = self
            .service
            .get_assistant_thread(&thread_id)
            .map(|d| d.messages)
            .unwrap_or_default();

        let user_msg_id = format!("amsg-u-{}", Uuid::new_v4());
        let assistant_msg_id = format!("amsg-a-{}", Uuid::new_v4());
        let run_id = format!("arun-{}", Uuid::new_v4());

        self.service.insert_assistant_message(
            &user_msg_id,
            &thread_id,
            AssistantMessageRole::User,
            prompt,
            &[],
            AssistantTurnStatus::Completed,
            if req.attach_current_context {
                req.context_snapshot.as_ref()
            } else {
                None
            },
            None,
        )?;
        self.service.insert_assistant_message(
            &assistant_msg_id,
            &thread_id,
            AssistantMessageRole::Assistant,
            "",
            &[],
            AssistantTurnStatus::Running,
            None,
            None,
        )?;

        let backend = match self.resolve_backend() {
            Ok(b) => b,
            Err(err) => {
                let err_msg = err.to_string();
                let _ = self.service.update_assistant_message_result(
                    &assistant_msg_id,
                    "",
                    &[],
                    AssistantTurnStatus::Error,
                    Some(&err_msg),
                );
                self.event_bus.publish(DaemonEvent::AssistantStream(
                    AssistantStreamEventDto {
                        run_id,
                        thread_id,
                        message_id: assistant_msg_id,
                        event: AssistantStreamEventKind::Error {
                            message: err_msg,
                            code: Some("AI_NOT_CONFIGURED".to_owned()),
                        },
                    },
                ));
                return Err(err);
            }
        };

        let accounts_summary = format_assistant_accounts_summary(
            &self.service.list_accounts().unwrap_or_default(),
        );
        let repair_lessons = self
            .service
            .list_recent_assistant_repair_lessons(5)
            .unwrap_or_default();
        let active_profile = self
            .service
            .get_active_user_profile()
            .ok()
            .flatten()
            .map(|p| p.prompt_text);
        let global_pref = self
            .service
            .get_active_preference_prompt()
            .unwrap_or_default();
        let redacted_email_ctx = if req.attach_current_context {
            self.build_redacted_context(req.context_snapshot.as_ref())
        } else {
            None
        };

        let assembled =
            build_assistant_context_prompt(&AssistantContextInput {
                accounts_summary: &accounts_summary,
                active_user_profile_prompt: active_profile.as_deref(),
                global_preference_prompt: &global_pref,
                repair_lessons: &repair_lessons,
                attach_current_context: req.attach_current_context,
                workspace_snapshot: req.context_snapshot.as_ref(),
                current_email_context_redacted: redacted_email_ctx.as_deref(),
                history: &existing_history,
                user_prompt: prompt,
            });

        let cancel = CancelToken::new();
        if let Ok(mut map) = self.active_runs.lock() {
            map.insert(run_id.clone(), cancel.clone());
        }

        let mut input = AssistantTurnInput::new(
            assembled.system_prompt,
            assembled.user_turn_prompt,
        );
        input.session_key = Some(thread_id.clone());
        input.timeout = Duration::from_secs(90);
        input.mcp_server.clone_from(&self.mcp_server);

        let service = self.service.clone();
        let bus = self.event_bus.clone();
        let active_runs = self.active_runs.clone();
        let runner = self.runner.clone();
        let run_id_bg = run_id.clone();
        let thread_id_bg = thread_id.clone();
        let assistant_msg_id_bg = assistant_msg_id.clone();

        spawn_assistant_task(async move {
            let acc_blocks: Arc<Mutex<Vec<AssistantBlockDto>>> =
                Arc::new(Mutex::new(Vec::new()));
            let acc_text: Arc<Mutex<String>> =
                Arc::new(Mutex::new(String::new()));

            let blocks_cb = acc_blocks.clone();
            let text_cb = acc_text.clone();
            let bus_cb = bus.clone();
            let run_cb = run_id_bg.clone();
            let thread_cb = thread_id_bg.clone();
            let msg_cb = assistant_msg_id_bg.clone();

            let on_event: Arc<dyn Fn(AssistantStreamEventKind) + Send + Sync> =
                Arc::new(move |ev| {
                    accumulate_stream_event(&ev, &blocks_cb, &text_cb);
                    bus_cb.publish(DaemonEvent::AssistantStream(
                        AssistantStreamEventDto {
                            run_id: run_cb.clone(),
                            thread_id: thread_cb.clone(),
                            message_id: msg_cb.clone(),
                            event: ev,
                        },
                    ));
                });

            let outcome = runner
                .run_turn(&backend, input, cancel.clone(), on_event)
                .await;

            if let Ok(mut map) = active_runs.lock() {
                map.remove(&run_id_bg);
            }

            let mut final_blocks =
                acc_blocks.lock().map(|g| g.clone()).unwrap_or_default();
            let fallback_tool_status =
                if outcome.is_ok() && !cancel.is_cancelled() {
                    AssistantToolStatus::Completed
                } else {
                    AssistantToolStatus::Error
                };
            for blk in &mut final_blocks {
                match blk {
                    AssistantBlockDto::Thinking { running, .. } => {
                        *running = false;
                    }
                    AssistantBlockDto::ToolCall { status, .. }
                        if *status == AssistantToolStatus::Running =>
                    {
                        *status = fallback_tool_status;
                    }
                    _ => {}
                }
            }
            let mut final_text =
                acc_text.lock().map(|g| g.clone()).unwrap_or_default();

            match outcome {
                Ok(out) => {
                    if cancel.is_cancelled() {
                        let _ = service.update_assistant_message_result(
                            &assistant_msg_id_bg,
                            &final_text,
                            &final_blocks,
                            AssistantTurnStatus::Cancelled,
                            None,
                        );
                        bus.publish(DaemonEvent::AssistantStream(
                            AssistantStreamEventDto {
                                run_id: run_id_bg,
                                thread_id: thread_id_bg,
                                message_id: assistant_msg_id_bg,
                                event: AssistantStreamEventKind::Done {
                                    status: AssistantTurnStatus::Cancelled,
                                },
                            },
                        ));
                    } else {
                        if final_text.trim().is_empty()
                            && !out.text.trim().is_empty()
                        {
                            final_text = out.text;
                        }
                        let (cleaned_md, surfaces) =
                            extract_and_validate_a2ui_blocks(&final_text);
                        final_text = cleaned_md;
                        let mut emitted_surfaces =
                            Vec::with_capacity(surfaces.len());
                        for surface in surfaces {
                            let msgs_clone = surface.messages.clone();
                            final_blocks.push(AssistantBlockDto::A2uiSurface {
                                surface_id: surface.surface_id.clone(),
                                messages: surface.messages,
                                action_state: None,
                            });
                            emitted_surfaces
                                .push((surface.surface_id, msgs_clone));
                        }
                        // Persist finalized surface blocks BEFORE emitting
                        // `Surface`/`Done` so immediate user clicks find the
                        // row in SQLite for idempotency and state writeback.
                        let _ = service.update_assistant_message_result(
                            &assistant_msg_id_bg,
                            &final_text,
                            &final_blocks,
                            AssistantTurnStatus::Completed,
                            None,
                        );
                        for (surface_id, messages) in emitted_surfaces {
                            bus.publish(DaemonEvent::AssistantStream(
                                AssistantStreamEventDto {
                                    run_id: run_id_bg.clone(),
                                    thread_id: thread_id_bg.clone(),
                                    message_id: assistant_msg_id_bg.clone(),
                                    event: AssistantStreamEventKind::Surface {
                                        surface_id,
                                        messages,
                                    },
                                },
                            ));
                        }
                        bus.publish(DaemonEvent::AssistantStream(
                            AssistantStreamEventDto {
                                run_id: run_id_bg,
                                thread_id: thread_id_bg,
                                message_id: assistant_msg_id_bg,
                                event: AssistantStreamEventKind::Done {
                                    status: AssistantTurnStatus::Completed,
                                },
                            },
                        ));
                    }
                }
                Err(err_msg) => {
                    let is_cancelled = cancel.is_cancelled()
                        || err_msg.to_ascii_lowercase().contains("cancel");
                    if is_cancelled {
                        let _ = service.update_assistant_message_result(
                            &assistant_msg_id_bg,
                            &final_text,
                            &final_blocks,
                            AssistantTurnStatus::Cancelled,
                            None,
                        );
                        bus.publish(DaemonEvent::AssistantStream(
                            AssistantStreamEventDto {
                                run_id: run_id_bg,
                                thread_id: thread_id_bg,
                                message_id: assistant_msg_id_bg,
                                event: AssistantStreamEventKind::Done {
                                    status: AssistantTurnStatus::Cancelled,
                                },
                            },
                        ));
                    } else {
                        let _ = service.update_assistant_message_result(
                            &assistant_msg_id_bg,
                            &final_text,
                            &final_blocks,
                            AssistantTurnStatus::Error,
                            Some(&err_msg),
                        );
                        bus.publish(DaemonEvent::AssistantStream(
                            AssistantStreamEventDto {
                                run_id: run_id_bg,
                                thread_id: thread_id_bg,
                                message_id: assistant_msg_id_bg,
                                event: AssistantStreamEventKind::Error {
                                    message: err_msg,
                                    code: Some("RUN_FAILED".to_owned()),
                                },
                            },
                        ));
                    }
                }
            }
        });

        Ok(SendAssistantMessageResponseDto {
            run_id,
            thread_id,
            user_message_id: user_msg_id,
            assistant_message_id: assistant_msg_id,
        })
    }

    /// Cooperatively cancel an active assistant turn.
    pub fn cancel_assistant_run(&self, run_id: &str) -> bool {
        let token = self
            .active_runs
            .lock()
            .ok()
            .and_then(|map| map.get(run_id.trim()).cloned());
        if let Some(tok) = token {
            tok.cancel();
            true
        } else {
            false
        }
    }

    /// Execute a controlled action emitted from an A2UI v1.0 surface.
    ///
    /// - L2 reversible writes (`archive_messages`, `trash_messages`,
    ///   `classify_messages`, `mark_rule`) run immediately with audit logging
    ///   and return `undoToken`.
    /// - L3 destructive operations (`expunge_messages`,
    ///   `bulk_cross_category_delete`, `high_risk_unsubscribe`,
    ///   `delete_category`) NEVER execute silently — they strictly enqueue into
    ///   `approval_queue` (`pending_batch_review`) and emit
    ///   [`DaemonEvent::ApprovalReviewRequested`].
    pub fn execute_assistant_a2ui_action(
        &self,
        req: &ExecuteAssistantA2uiActionRequest,
    ) -> Result<ExecuteAssistantA2uiActionResponseDto, CoreError> {
        let (action, args) = normalize_assistant_a2ui_action(req)?;

        match action.as_str() {
            "archive_messages" | "trash_messages" | "classify_messages"
            | "mark_rule" | "create_category" => {
                let args_snapshot = args.clone();
                let res = self
                    .service
                    .call_mcp_tool(
                        McpAccessMode::ReadWrite,
                        &action,
                        args,
                        true,
                    )
                    .map_err(|e| CoreError::InvalidInput(e.message))?;
                // Auto-escalated `trash_messages` returns pending approval metadata.
                let escalated = res
                    .get("status")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s == "pending_batch_review")
                    || res.get("approvalId").is_some();
                if escalated {
                    let approval_id = res
                        .get("approvalId")
                        .or_else(|| res.get("proposalId"))
                        .or_else(|| res.get("id"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let pending_count = self
                        .service
                        .list_pending_approval_ids()
                        .map_or(1, |ids| {
                            u32::try_from(ids.len().max(1)).unwrap_or(u32::MAX)
                        });
                    let proposal_ids = approval_id.iter().cloned().collect();
                    self.event_bus.publish(
                        DaemonEvent::ApprovalReviewRequested {
                            trigger: ApprovalReviewTrigger::UrgentInteractive,
                            proposal_ids,
                            pending_count,
                            urgent: true,
                        },
                    );
                    return Ok(ExecuteAssistantA2uiActionResponseDto {
                        status: "queued_for_approval".to_owned(),
                        message: "高危操作已加入审批队列，等待桌面确认"
                            .to_owned(),
                        undo_token: None,
                        approval_id,
                        already_executed: false,
                    });
                }
                let undo_token = res
                    .get("undoToken")
                    .or_else(|| res.get("undo_token"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                Ok(ExecuteAssistantA2uiActionResponseDto {
                    status: "executed".to_owned(),
                    message: format_a2ui_action_result_message(
                        &action,
                        &args_snapshot,
                        Some(&res),
                        None,
                    ),
                    undo_token,
                    approval_id: None,
                    already_executed: false,
                })
            }
            "expunge_messages"
            | "bulk_cross_category_delete"
            | "high_risk_unsubscribe"
            | "send_email"
            | "delete_category"
            | "update_category" => {
                let res = self
                    .service
                    .call_mcp_tool(
                        McpAccessMode::ReadWrite,
                        &action,
                        args,
                        true,
                    )
                    .map_err(|e| CoreError::InvalidInput(e.message))?;
                let approval_id = res
                    .get("approvalId")
                    .or_else(|| res.get("proposalId"))
                    .or_else(|| res.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let pending_count =
                    self.service.list_pending_approval_ids().map_or(1, |ids| {
                        u32::try_from(ids.len().max(1)).unwrap_or(u32::MAX)
                    });
                let proposal_ids = approval_id.iter().cloned().collect();
                self.event_bus
                    .publish(DaemonEvent::ApprovalReviewRequested {
                        trigger: ApprovalReviewTrigger::UrgentInteractive,
                        proposal_ids,
                        pending_count,
                        urgent: true,
                    });
                Ok(ExecuteAssistantA2uiActionResponseDto {
                    status: "queued_for_approval".to_owned(),
                    message: "高危操作已加入审批队列，等待桌面确认".to_owned(),
                    undo_token: None,
                    approval_id,
                    already_executed: false,
                })
            }
            other => Err(CoreError::InvalidInput(format!(
                "disallowed A2UI action `{other}`"
            ))),
        }
    }

    /// Validate untrusted A2UI messages through `tuulik-core`'s allowlist.
    pub fn validate_surface(messages: &[Value]) -> Result<(), String> {
        validate_a2ui_messages(messages).map(|_| ())
    }
}

/// Format a natural Chinese user-facing status message for a completed A2UI
/// action without exposing internal MCP tool identifiers.
pub(crate) fn format_a2ui_action_result_message(
    action: &str,
    args: &Value,
    result: Option<&Value>,
    explicit_count: Option<u32>,
) -> String {
    let count = explicit_count
        .filter(|&n| n > 0)
        .or_else(|| {
            result.and_then(|res| {
                [
                    "affectedCount",
                    "executedCount",
                    "updatedCount",
                    "classifiedCount",
                    "trashedCount",
                    "archivedCount",
                ]
                .into_iter()
                .find_map(|key| {
                    res.get(key)
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                        .filter(|&n| n > 0)
                })
            })
        })
        .or_else(|| {
            args.get("messageIds")
                .and_then(Value::as_array)
                .map(|arr| u32::try_from(arr.len()).unwrap_or(u32::MAX))
                .filter(|&n| n > 0)
        });

    match action {
        "trash_messages" => count.map_or_else(
            || "已移入回收站".to_owned(),
            |n| format!("已将 {n} 封邮件移入回收站"),
        ),
        "archive_messages" => count.map_or_else(
            || "已归档邮件".to_owned(),
            |n| format!("已归档 {n} 封邮件"),
        ),
        "expunge_messages" => count.map_or_else(
            || "已彻底删除邮件".to_owned(),
            |n| format!("已彻底删除 {n} 封邮件"),
        ),
        "bulk_cross_category_delete" => {
            match args.get("action").and_then(Value::as_str).map(str::trim) {
                Some("trash") => count.map_or_else(
                    || "已移入回收站".to_owned(),
                    |n| format!("已将 {n} 封邮件移入回收站"),
                ),
                Some("expunge") => count.map_or_else(
                    || "已彻底删除邮件".to_owned(),
                    |n| format!("已彻底删除 {n} 封邮件"),
                ),
                _ => count.map_or_else(
                    || "已完成批量清理".to_owned(),
                    |n| format!("已批量清理 {n} 封邮件"),
                ),
            }
        }
        "classify_messages" => count.map_or_else(
            || "已更新邮件分类".to_owned(),
            |n| format!("已更新 {n} 封邮件分类"),
        ),
        "mark_rule" => "已应用分类规则".to_owned(),
        "create_category" => "已创建分类".to_owned(),
        "update_category" => "已更新分类".to_owned(),
        "delete_category" => "已删除分类".to_owned(),
        "high_risk_unsubscribe" => "已提交退订请求".to_owned(),
        "send_email" => "邮件已发送".to_owned(),
        _ => "操作已完成".to_owned(),
    }
}

fn normalize_recipient_value(val: Option<&Value>) -> Value {
    let Some(v) = val else {
        return Value::Array(Vec::new());
    };
    match v {
        Value::Array(arr) => {
            let items: Vec<Value> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(|s| Value::String(s.to_owned()))
                .collect();
            Value::Array(items)
        }
        Value::String(s) => {
            let items: Vec<Value> = s
                .split([';', ','])
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(|part| Value::String(part.to_owned()))
                .collect();
            Value::Array(items)
        }
        _ => Value::Array(Vec::new()),
    }
}

/// Map deterministic A2UI surface action names and tolerant LLM field aliases
/// onto canonical MCP tool names and JSON arguments.
pub(crate) fn normalize_assistant_a2ui_action(
    req: &ExecuteAssistantA2uiActionRequest,
) -> Result<(String, Value), CoreError> {
    let raw_action = req.action_name.trim();
    let raw_args = if req.context.is_object() {
        req.context.clone()
    } else {
        json!({})
    };

    match raw_action {
        "cleanup_confirm" => {
            let sub = raw_args
                .get("action")
                .and_then(Value::as_str)
                .map_or("", str::trim);
            let tool = match sub {
                "expunge" => "expunge_messages",
                "trash" => "trash_messages",
                "archive" => "archive_messages",
                other => {
                    return Err(CoreError::InvalidInput(format!(
                        "disallowed cleanup_confirm action `{other}`"
                    )));
                }
            };
            let mut mapped = serde_json::Map::new();
            if let Some(ids) = raw_args.get("messageIds") {
                mapped.insert("messageIds".to_owned(), ids.clone());
            }
            if let Some(reason) = raw_args.get("reason") {
                mapped.insert("reason".to_owned(), reason.clone());
            }
            Ok((tool.to_owned(), Value::Object(mapped)))
        }
        "rule_apply" => {
            let mut mapped = serde_json::Map::new();
            for (src, dst) in [
                ("matchType", "matchType"),
                ("matchValue", "matchValue"),
                ("targetCategoryId", "targetCategoryId"),
                ("urgency", "urgencyOverride"),
                ("urgencyOverride", "urgencyOverride"),
                ("accountScope", "accountScope"),
                ("messageId", "messageId"),
                ("userReason", "userReason"),
                ("pinned", "pinned"),
            ] {
                if let Some(val) = raw_args.get(src) {
                    mapped.insert(dst.to_owned(), val.clone());
                }
            }
            Ok(("mark_rule".to_owned(), Value::Object(mapped)))
        }
        "send_email" | "send_mail" | "sendEmail" => {
            let mut mapped = serde_json::Map::new();
            mapped.insert(
                "to".to_owned(),
                normalize_recipient_value(raw_args.get("to")),
            );
            mapped.insert(
                "cc".to_owned(),
                normalize_recipient_value(raw_args.get("cc")),
            );
            mapped.insert(
                "bcc".to_owned(),
                normalize_recipient_value(raw_args.get("bcc")),
            );
            let account_id =
                ["accountId", "account_id", "from", "fromEmail", "account"]
                    .iter()
                    .find_map(|k| {
                        raw_args
                            .get(*k)
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    });
            if let Some(id) = account_id {
                mapped.insert(
                    "accountId".to_owned(),
                    Value::String(id.to_owned()),
                );
            }
            let subject = raw_args
                .get("subject")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            mapped.insert("subject".to_owned(), Value::String(subject));
            let body_text =
                ["bodyText", "body_text", "body", "content", "text"]
                    .iter()
                    .find_map(|k| raw_args.get(*k).and_then(Value::as_str));
            if let Some(text) = body_text {
                mapped.insert(
                    "bodyText".to_owned(),
                    Value::String(text.to_owned()),
                );
            }
            let body_html = ["bodyHtml", "body_html", "html"]
                .iter()
                .find_map(|k| raw_args.get(*k).and_then(Value::as_str));
            if let Some(html) = body_html {
                mapped.insert(
                    "bodyHtml".to_owned(),
                    Value::String(html.to_owned()),
                );
            }
            if let Some(reason) = raw_args.get("reason").and_then(Value::as_str)
            {
                mapped.insert(
                    "reason".to_owned(),
                    Value::String(reason.to_owned()),
                );
            }
            if let Some(urgent) =
                raw_args.get("urgentInteractive").and_then(Value::as_bool)
            {
                mapped.insert(
                    "urgentInteractive".to_owned(),
                    Value::Bool(urgent),
                );
            }
            Ok(("send_email".to_owned(), Value::Object(mapped)))
        }
        other => Ok((other.to_owned(), raw_args)),
    }
}

fn accumulate_stream_event(
    ev: &AssistantStreamEventKind,
    blocks: &Arc<Mutex<Vec<AssistantBlockDto>>>,
    text: &Arc<Mutex<String>>,
) {
    match ev {
        AssistantStreamEventKind::ThinkingDelta { delta } => {
            if let Ok(mut list) = blocks.lock() {
                if let Some(AssistantBlockDto::Thinking {
                    text: t,
                    running,
                    ..
                }) = list.last_mut()
                {
                    t.push_str(delta);
                    *running = true;
                } else {
                    let next_id = format!("th-{}", list.len());
                    list.push(AssistantBlockDto::Thinking {
                        id: next_id,
                        text: delta.clone(),
                        running: true,
                    });
                }
            }
        }
        AssistantStreamEventKind::TextDelta { delta } => {
            if let Ok(mut buf) = text.lock() {
                buf.push_str(delta);
            }
            if let Ok(mut list) = blocks.lock() {
                for blk in &mut *list {
                    if let AssistantBlockDto::Thinking { running, .. } = blk {
                        *running = false;
                    }
                }
                if let Some(AssistantBlockDto::Text { text: t, .. }) =
                    list.last_mut()
                {
                    t.push_str(delta);
                } else {
                    let next_id = format!("tx-{}", list.len());
                    list.push(AssistantBlockDto::Text {
                        id: next_id,
                        text: delta.clone(),
                    });
                }
            }
        }
        AssistantStreamEventKind::ToolCall {
            tool_call_id,
            name,
            title,
            status,
            summary,
            undo_token,
        } => {
            if let Ok(mut list) = blocks.lock() {
                if let Some(AssistantBlockDto::ToolCall {
                    status: st,
                    summary: sm,
                    undo_token: ut,
                    ..
                }) = list.iter_mut().find(|b| {
                    matches!(b, AssistantBlockDto::ToolCall { tool_call_id: id, .. } if id == tool_call_id)
                }) {
                    *st = *status;
                    if summary.is_some() {
                        sm.clone_from(summary);
                    }
                    if undo_token.is_some() {
                        ut.clone_from(undo_token);
                    }
                } else {
                    list.push(AssistantBlockDto::ToolCall {
                        tool_call_id: tool_call_id.clone(),
                        name: name.clone(),
                        title: title.clone(),
                        status: *status,
                        summary: summary.clone(),
                        undo_token: undo_token.clone(),
                    });
                }
            }
        }
        AssistantStreamEventKind::Surface {
            surface_id,
            messages,
        } => {
            if let Ok(mut list) = blocks.lock() {
                list.push(AssistantBlockDto::A2uiSurface {
                    surface_id: surface_id.clone(),
                    messages: messages.clone(),
                    action_state: None,
                });
            }
        }
        AssistantStreamEventKind::StageChanged { .. }
        | AssistantStreamEventKind::Done { .. }
        | AssistantStreamEventKind::Error { .. } => {}
    }
}

fn spawn_assistant_task<F>(fut: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        drop(handle.spawn(fut));
    } else {
        let _ = std::thread::Builder::new()
            .name("tuulik-assistant-turn".to_owned())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(fut);
                }
            });
    }
}
