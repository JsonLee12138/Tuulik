//! `SQLite` persistence for AI engine configuration (`ai_config`), Wind Chime
//! notification policy (`notification_policy`), and active preference prompts.

use rusqlite::{OptionalExtension, params};

use super::{Storage, parse_db_enum};
use crate::acp::{
    AcpAgentPreset, AcpConfigDto, AcpPermissionPolicy, validate_acp_config,
};
use crate::adapters::DigestDeliveryMode;
use crate::bell::NotificationPolicyDto;
use crate::distillation::estimate_text_tokens;
use crate::dto::{
    AiEngineConfigDto, CliPreset, DEFAULT_GENERATIVE_ENDPOINT,
    DEFAULT_GENERATIVE_MODEL, DEFAULT_LOCAL_LLM_ENDPOINT,
    DEFAULT_LOCAL_LLM_MODEL, DecisionSlotConfigDto, DecisionSlotProvider,
    GenerativeSlotConfigDto, GenerativeSlotProvider, PrivacySettingsDto,
};
use crate::error::CoreError;

impl Storage {
    /// Load persisted [`PrivacySettingsDto`] (defaults to `mask_otp_in_display = false`,
    /// `diagnostics_enabled = true`).
    pub fn get_privacy_settings(
        &self,
    ) -> Result<PrivacySettingsDto, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT mask_otp_in_display, diagnostics_enabled FROM privacy_settings WHERE id = 1",
                [],
                |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? != 0)),
            )
            .optional()?;
        Ok(row.map_or_else(
            PrivacySettingsDto::default,
            |(mask_otp_in_display, diagnostics_enabled)| PrivacySettingsDto {
                mask_otp_in_display,
                diagnostics_enabled,
            },
        ))
    }

    /// Persist [`PrivacySettingsDto`] into `privacy_settings` singleton row 1.
    pub fn save_privacy_settings(
        &self,
        settings: PrivacySettingsDto,
        updated_at: i64,
    ) -> Result<PrivacySettingsDto, CoreError> {
        self.conn.execute(
            "INSERT INTO privacy_settings (id, mask_otp_in_display, diagnostics_enabled, updated_at)
             VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                mask_otp_in_display = excluded.mask_otp_in_display,
                diagnostics_enabled = excluded.diagnostics_enabled,
                updated_at = excluded.updated_at",
            params![
                i32::from(settings.mask_otp_in_display),
                i32::from(settings.diagnostics_enabled),
                updated_at,
            ],
        )?;
        Ok(settings)
    }

    /// Load persisted [`AiEngineConfigDto`] (falls back to defaults if row 1
    /// is missing).
    pub fn get_ai_config(&self) -> Result<AiEngineConfigDto, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT
                    decision_enabled, decision_provider, decision_endpoint,
                    decision_model, decision_credential_id,
                    confidence_threshold, generative_provider,
                    generative_endpoint, generative_model,
                    generative_credential_id, cli_preset, cli_command,
                    cli_extra_args_json, global_preference_prompt,
                    otp_bypass_silent, updated_at
                 FROM ai_config
                 WHERE id = 1",
                [],
                |r| {
                    let dec_enabled: i64 = r.get(0)?;
                    let dec_prov_raw: String = r.get(1)?;
                    let gen_prov_raw: String = r.get(6)?;
                    let cli_preset_raw: Option<String> = r.get(10)?;
                    let extra_args_json: String = r.get(12)?;
                    let otp_bypass: i64 = r.get(14)?;
                    let updated_at: i64 = r.get(15)?;

                    let decision_provider = parse_db_enum(
                        1,
                        &dec_prov_raw,
                        DecisionSlotProvider::from_db,
                    )?;
                    let mut generative_provider = parse_db_enum(
                        6,
                        &gen_prov_raw,
                        GenerativeSlotProvider::from_db,
                    )?;
                    let mut generative_endpoint: String = r.get(7)?;
                    let mut generative_model: String = r.get(8)?;
                    let generative_credential_id: Option<String> = r.get(9)?;
                    let cli_preset = match cli_preset_raw {
                        Some(raw) if !raw.is_empty() => {
                            Some(parse_db_enum(10, &raw, CliPreset::from_db)?)
                        }
                        _ => None,
                    };
                    let cli_extra_args: Vec<String> =
                        serde_json::from_str(&extra_args_json)
                            .unwrap_or_default();

                    if updated_at == 0
                        && generative_provider == GenerativeSlotProvider::OpenAi
                        && generative_credential_id.is_none()
                        && generative_endpoint == DEFAULT_GENERATIVE_ENDPOINT
                        && generative_model == DEFAULT_GENERATIVE_MODEL
                    {
                        generative_provider = GenerativeSlotProvider::LocalLlm;
                        DEFAULT_LOCAL_LLM_ENDPOINT
                            .clone_into(&mut generative_endpoint);
                        DEFAULT_LOCAL_LLM_MODEL
                            .clone_into(&mut generative_model);
                    }

                    Ok(AiEngineConfigDto {
                        decision_slot: DecisionSlotConfigDto {
                            enabled: dec_enabled != 0,
                            provider: decision_provider,
                            endpoint: r.get(2)?,
                            model: r.get(3)?,
                            credential_id: r.get(4)?,
                            confidence_threshold: r.get(5)?,
                        },
                        generative_slot: GenerativeSlotConfigDto {
                            provider: generative_provider,
                            endpoint: generative_endpoint,
                            model: generative_model,
                            credential_id: generative_credential_id,
                            cli_preset,
                            cli_command: r.get(11)?,
                            cli_extra_args,
                        },
                        global_preference_prompt: r.get(13)?,
                        otp_bypass_silent: otp_bypass != 0,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    /// Atomically persist [`AiEngineConfigDto`], synchronize
    /// `otp_bypass_silent` with `notification_policy`, and update the active
    /// `user_profile_prompts` entry when `global_preference_prompt` changes.
    pub fn save_ai_config(
        &mut self,
        config: &AiEngineConfigDto,
        updated_at: i64,
    ) -> Result<AiEngineConfigDto, CoreError> {
        let extra_args_json =
            serde_json::to_string(&config.generative_slot.cli_extra_args)?;
        let tx = self.conn.transaction()?;
        let prev_global_prompt: String = tx
            .query_row(
                "SELECT global_preference_prompt FROM ai_config WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default();
        tx.execute(
            "INSERT INTO ai_config (
                id, decision_enabled, decision_provider, decision_endpoint,
                decision_model, decision_credential_id, confidence_threshold,
                generative_provider, generative_endpoint, generative_model,
                generative_credential_id, cli_preset, cli_command,
                cli_extra_args_json, global_preference_prompt,
                otp_bypass_silent, updated_at
            ) VALUES (
                1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16
            )
            ON CONFLICT(id) DO UPDATE SET
                decision_enabled = excluded.decision_enabled,
                decision_provider = excluded.decision_provider,
                decision_endpoint = excluded.decision_endpoint,
                decision_model = excluded.decision_model,
                decision_credential_id = excluded.decision_credential_id,
                confidence_threshold = excluded.confidence_threshold,
                generative_provider = excluded.generative_provider,
                generative_endpoint = excluded.generative_endpoint,
                generative_model = excluded.generative_model,
                generative_credential_id = excluded.generative_credential_id,
                cli_preset = excluded.cli_preset,
                cli_command = excluded.cli_command,
                cli_extra_args_json = excluded.cli_extra_args_json,
                global_preference_prompt = excluded.global_preference_prompt,
                otp_bypass_silent = excluded.otp_bypass_silent,
                updated_at = excluded.updated_at",
            params![
                i32::from(config.decision_slot.enabled),
                config.decision_slot.provider.as_str(),
                config.decision_slot.endpoint,
                config.decision_slot.model,
                config.decision_slot.credential_id,
                config.decision_slot.confidence_threshold,
                config.generative_slot.provider.as_str(),
                config.generative_slot.endpoint,
                config.generative_slot.model,
                config.generative_slot.credential_id,
                config
                    .generative_slot
                    .cli_preset
                    .as_ref()
                    .map(CliPreset::as_str),
                config.generative_slot.cli_command,
                extra_args_json,
                config.global_preference_prompt,
                i32::from(config.otp_bypass_silent),
                updated_at,
            ],
        )?;

        // Keep `otp_bypass_silent` synchronized in `notification_policy`.
        tx.execute(
            "UPDATE notification_policy
             SET otp_bypass_silent = ?1, updated_at = ?2
             WHERE id = 1",
            params![i32::from(config.otp_bypass_silent), updated_at],
        )?;

        // Sync active `user_profile_prompts` row ONLY when the user explicitly
        // changed `ai_config.global_preference_prompt` (never clobber an active
        // distilled/manually edited profile when saving unrelated AI settings).
        if prev_global_prompt != config.global_preference_prompt {
            tx.execute(
                "UPDATE user_profile_prompts SET is_active = 0 WHERE is_active = 1",
                [],
            )?;
            let trimmed = config.global_preference_prompt.trim();
            if !trimmed.is_empty() {
                let token_count =
                    i64::try_from(estimate_text_tokens(trimmed)).unwrap_or(500);
                tx.execute(
                    "INSERT INTO user_profile_prompts (
                        prompt_text, distill_run_id, is_active, token_count,
                        created_at
                     ) VALUES (?1, NULL, 1, ?2, ?3)",
                    params![trimmed, token_count, updated_at],
                )?;
            }
        }

        tx.commit()?;
        self.get_ai_config()
    }

    /// Load the active global preference prompt from `user_profile_prompts`
    /// with fallback to `ai_config.global_preference_prompt`.
    pub fn get_active_preference_prompt(&self) -> Result<String, CoreError> {
        let active: Option<String> = self
            .conn
            .query_row(
                "SELECT prompt_text
                 FROM user_profile_prompts
                 WHERE is_active = 1
                 ORDER BY version DESC
                 LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(prompt) = active
            && !prompt.trim().is_empty()
        {
            return Ok(prompt);
        }
        Ok(self.get_ai_config()?.global_preference_prompt)
    }

    /// Load persisted [`NotificationPolicyDto`] (falls back to defaults if
    /// row 1 is missing).
    pub fn get_notification_policy(
        &self,
    ) -> Result<NotificationPolicyDto, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT
                    digest_interval_minutes, digest_fixed_times_json,
                    quiet_hours_enabled, quiet_hours_start, quiet_hours_end,
                    otp_bypass_quiet_hours, otp_bypass_silent,
                    digest_delivery_mode
                 FROM notification_policy
                 WHERE id = 1",
                [],
                |r| {
                    let interval: i64 = r.get(0)?;
                    let times_json: String = r.get(1)?;
                    let quiet_enabled: i64 = r.get(2)?;
                    let otp_quiet: i64 = r.get(5)?;
                    let otp_silent: i64 = r.get(6)?;
                    let mode_raw: String = r.get(7)?;
                    let digest_fixed_times: Vec<String> =
                        serde_json::from_str(&times_json).unwrap_or_default();
                    let digest_delivery_mode = parse_db_enum(
                        7,
                        &mode_raw,
                        DigestDeliveryMode::from_db,
                    )?;
                    Ok(NotificationPolicyDto {
                        digest_interval_minutes: interval.clamp(1, 1_440)
                            as u32,
                        digest_fixed_times,
                        quiet_hours_enabled: quiet_enabled != 0,
                        quiet_hours_start: r.get(3)?,
                        quiet_hours_end: r.get(4)?,
                        otp_bypass_quiet_hours: otp_quiet != 0,
                        otp_bypass_silent: otp_silent != 0,
                        digest_delivery_mode,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    /// Atomically persist [`NotificationPolicyDto`] and synchronize
    /// `otp_bypass_silent` into `ai_config`.
    pub fn save_notification_policy(
        &mut self,
        policy: &NotificationPolicyDto,
        updated_at: i64,
    ) -> Result<NotificationPolicyDto, CoreError> {
        let times_json = serde_json::to_string(&policy.digest_fixed_times)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO notification_policy (
                id, digest_interval_minutes, digest_fixed_times_json,
                quiet_hours_enabled, quiet_hours_start, quiet_hours_end,
                otp_bypass_quiet_hours, otp_bypass_silent,
                digest_delivery_mode, updated_at
            ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(id) DO UPDATE SET
                digest_interval_minutes = excluded.digest_interval_minutes,
                digest_fixed_times_json = excluded.digest_fixed_times_json,
                quiet_hours_enabled = excluded.quiet_hours_enabled,
                quiet_hours_start = excluded.quiet_hours_start,
                quiet_hours_end = excluded.quiet_hours_end,
                otp_bypass_quiet_hours = excluded.otp_bypass_quiet_hours,
                otp_bypass_silent = excluded.otp_bypass_silent,
                digest_delivery_mode = excluded.digest_delivery_mode,
                updated_at = excluded.updated_at",
            params![
                i64::from(policy.digest_interval_minutes),
                times_json,
                i32::from(policy.quiet_hours_enabled),
                policy.quiet_hours_start,
                policy.quiet_hours_end,
                i32::from(policy.otp_bypass_quiet_hours),
                i32::from(policy.otp_bypass_silent),
                policy.digest_delivery_mode.as_str(),
                updated_at,
            ],
        )?;
        tx.execute(
            "UPDATE ai_config
             SET otp_bypass_silent = ?1, updated_at = ?2
             WHERE id = 1",
            params![i32::from(policy.otp_bypass_silent), updated_at],
        )?;
        tx.commit()?;
        self.get_notification_policy()
    }

    /// Load persisted [`AcpConfigDto`] (falls back to defaults if row 1 is
    /// missing).
    pub fn get_acp_config(&self) -> Result<AcpConfigDto, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT
                    enabled, agent_preset, command, args_json, working_dir,
                    model, permission_policy, system_prompt,
                    forward_analyzed_notifications,
                    forward_every_message_update, allow_verification_codes
                 FROM acp_config
                 WHERE id = 1",
                [],
                |r| {
                    let enabled_i: i64 = r.get(0)?;
                    let preset_raw: String = r.get(1)?;
                    let args_json: String = r.get(3)?;
                    let permission_raw: String = r.get(6)?;
                    let forward_notif: i64 = r.get(8)?;
                    let forward_update: i64 = r.get(9)?;
                    let allow_otp: i64 = r.get(10)?;
                    let agent_preset =
                        parse_db_enum(1, &preset_raw, AcpAgentPreset::from_db)?;
                    let permission_policy = parse_db_enum(
                        6,
                        &permission_raw,
                        AcpPermissionPolicy::from_db,
                    )?;
                    let args: Vec<String> =
                        serde_json::from_str(&args_json).unwrap_or_default();
                    Ok(AcpConfigDto {
                        enabled: enabled_i != 0,
                        agent_preset,
                        command: r.get(2)?,
                        args,
                        working_dir: r.get(4)?,
                        model: r.get(5)?,
                        permission_policy,
                        system_prompt: r.get(7)?,
                        forward_analyzed_notifications: forward_notif != 0,
                        forward_every_message_update: forward_update != 0,
                        allow_verification_codes: allow_otp != 0,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    /// Validate and atomically persist [`AcpConfigDto`] in `acp_config`.
    pub fn save_acp_config(
        &mut self,
        raw: &AcpConfigDto,
        updated_at: i64,
    ) -> Result<AcpConfigDto, CoreError> {
        let config = validate_acp_config(raw)?;
        let args_json = serde_json::to_string(&config.args)?;
        self.conn.execute(
            "INSERT INTO acp_config (
                id, enabled, agent_preset, command, args_json, working_dir,
                model, permission_policy, system_prompt,
                forward_analyzed_notifications, forward_every_message_update,
                allow_verification_codes, updated_at
             ) VALUES (
                1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12
             )
             ON CONFLICT(id) DO UPDATE SET
                enabled = excluded.enabled,
                agent_preset = excluded.agent_preset,
                command = excluded.command,
                args_json = excluded.args_json,
                working_dir = excluded.working_dir,
                model = excluded.model,
                permission_policy = excluded.permission_policy,
                system_prompt = excluded.system_prompt,
                forward_analyzed_notifications = excluded.forward_analyzed_notifications,
                forward_every_message_update = excluded.forward_every_message_update,
                allow_verification_codes = excluded.allow_verification_codes,
                updated_at = excluded.updated_at",
            params![
                i32::from(config.enabled),
                config.agent_preset.as_str(),
                config.command,
                args_json,
                config.working_dir,
                config.model,
                config.permission_policy.as_str(),
                config.system_prompt,
                i32::from(config.forward_analyzed_notifications),
                i32::from(config.forward_every_message_update),
                i32::from(config.allow_verification_codes),
                updated_at,
            ],
        )?;
        self.get_acp_config()
    }
}
