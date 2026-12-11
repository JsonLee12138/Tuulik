//! Wind Chime (风铃) 3-tier notification scheduling core (`Instant` / `Digest`
//! / `Silent`), persistent `SQLite` digest buffering, DND quiet hours, and OTP
//! anti-mute safety valve (`JSO-385`).

pub mod digest_buffer;
pub mod dto;
pub mod scheduler;

pub use self::digest_buffer::{
    DigestBufferItem, MAX_NATIVE_DIGEST_STACK, PendingDigestRow,
    account_digest_thread_group_id, build_digest_batch_payload,
    build_digest_summary_payload,
};
pub use self::dto::{
    DigestBatchMessageDto, FailedReplyDraftDto, GetOutboundReplyRequest,
    ListDigestBatchRequest, ListDigestBatchResponseDto, NotificationPolicyDto,
    SendQuickReplyRequest, SendQuickReplyResponseDto, parse_hhmm_minutes,
    validate_notification_policy,
};
pub use self::scheduler::{
    BellMailEvent, BellRouteOutcome, DigestFlushOutcome, PreparedBellAction,
    PreparedDigestBatch, PreparedDigestFlush, build_instant_payload,
    compute_reply_capable, dispatch_bell_event, flush_digest_buffer_if_due,
    is_in_quiet_hours, prepare_bell_dispatch, prepare_due_digest_batch,
    prepare_due_digest_flush,
};

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tempfile::TempDir;

    use super::{
        BellMailEvent, BellRouteOutcome, DigestFlushOutcome,
        compute_reply_capable, dispatch_bell_event, flush_digest_buffer_if_due,
        is_in_quiet_hours,
    };
    use crate::adapters::{NotificationPayload, NotificationSink};
    use crate::bell::NotificationPolicyDto;
    use crate::domain::{AuthMode, SyncStatus, TriageSource, Urgency};
    use crate::dto::{NewAccount, NewMessage};
    use crate::error::CoreError;
    use crate::storage::Storage;

    #[derive(Debug, Default)]
    struct CapturingSink {
        sent: Mutex<Vec<NotificationPayload>>,
    }

    impl CapturingSink {
        fn items(&self) -> Vec<NotificationPayload> {
            self.sent.lock().expect("lock").clone()
        }
    }

    impl NotificationSink for CapturingSink {
        fn send(&self, payload: &NotificationPayload) -> Result<(), CoreError> {
            self.sent.lock().expect("lock").push(payload.clone());
            Ok(())
        }
    }

    fn seed_msg(storage: &Storage, msg_id: &str, uid: i64) {
        let _ = storage.insert_account(&NewAccount {
            id: "acc-bell".to_owned(),
            email: "bell@example.com".to_owned(),
            display_name: "Bell".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-bell".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        });
        storage
            .insert_message(&NewMessage {
                id: msg_id.to_owned(),
                account_id: "acc-bell".to_owned(),
                remote_uid: uid,
                thread_id: format!("thr-{uid}"),
                from_name: None,
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                subject: format!("Subject {uid}"),
                snippet: "Body".to_owned(),
                body_text: "Body".to_owned(),
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_000 + uid,
            })
            .expect("seed msg");
    }

    #[test]
    fn quiet_hours_handles_overnight_and_same_day_windows() {
        let overnight = NotificationPolicyDto {
            quiet_hours_enabled: true,
            quiet_hours_start: "22:00".to_owned(),
            quiet_hours_end: "08:00".to_owned(),
            ..NotificationPolicyDto::default()
        };
        assert!(is_in_quiet_hours(&overnight, "22:00"));
        assert!(is_in_quiet_hours(&overnight, "23:45"));
        assert!(is_in_quiet_hours(&overnight, "00:15"));
        assert!(is_in_quiet_hours(&overnight, "07:59"));
        assert!(!is_in_quiet_hours(&overnight, "08:00"));
        assert!(!is_in_quiet_hours(&overnight, "15:30"));

        let same_day = NotificationPolicyDto {
            quiet_hours_enabled: true,
            quiet_hours_start: "12:00".to_owned(),
            quiet_hours_end: "14:00".to_owned(),
            ..NotificationPolicyDto::default()
        };
        assert!(is_in_quiet_hours(&same_day, "12:30"));
        assert!(!is_in_quiet_hours(&same_day, "14:00"));
        assert!(!is_in_quiet_hours(&same_day, "11:59"));
    }

    #[test]
    fn instant_otp_safety_valve_and_pinned_silent_rule_respected() {
        let storage = Storage::open_in_memory().expect("db");
        seed_msg(&storage, "m-otp-1", 1);
        seed_msg(&storage, "m-otp-2", 2);
        seed_msg(&storage, "m-silent", 3);

        let sink = CapturingSink::default();
        let policy = NotificationPolicyDto {
            quiet_hours_enabled: true,
            quiet_hours_start: "22:00".to_owned(),
            quiet_hours_end: "08:00".to_owned(),
            otp_bypass_quiet_hours: true,
            otp_bypass_silent: true,
            ..NotificationPolicyDto::default()
        };

        // 1. High-confidence OTP bypasses BOTH Silent and Quiet Hours (23:30).
        let otp_event = BellMailEvent {
            message_id: "m-otp-1".to_owned(),
            account_id: "acc-bell".to_owned(),
            from_email: "security@cloud.io".to_owned(),
            subject: "登录验证码".to_owned(),
            category_id: "promo".to_owned(),
            category_name: "Promotions".to_owned(),
            urgency: Urgency::Silent,
            ai_summary: None,
            extracted_otp: Some("482910".to_owned()),
            otp_confidence: 0.98,
            otp_action_hint: Some("一键复制验证码 482910".to_owned()),
            matched_pinned_silent_rule: false,
            received_at: 1_700_000_001,
            reply_capable: false,
        };
        let res1 = dispatch_bell_event(
            &storage,
            &sink,
            &policy,
            &otp_event,
            "23:30",
            1_700_000_001,
        )
        .expect("dispatch otp");
        assert!(matches!(
            res1,
            BellRouteOutcome::SentInstant {
                bypassed_silent: true,
                bypassed_quiet_hours: true,
                ..
            }
        ));
        assert_eq!(sink.items().len(), 1);
        assert_eq!(sink.items()[0].otp_code.as_deref(), Some("482910"));
        assert!(sink.items()[0].body.contains("一键复制验证码"));

        // 2. User-pinned Silent rule is NOT bypassed even by high-confidence OTP.
        let mut pinned_otp = otp_event;
        pinned_otp.message_id = "m-otp-2".to_owned();
        pinned_otp.matched_pinned_silent_rule = true;
        let res2 = dispatch_bell_event(
            &storage,
            &sink,
            &policy,
            &pinned_otp,
            "23:30",
            1_700_000_002,
        )
        .expect("dispatch pinned");
        assert_eq!(res2, BellRouteOutcome::SuppressedSilent);
        assert_eq!(sink.items().len(), 1);

        // 3. Regular Silent produces zero popups.
        let regular_silent = BellMailEvent {
            message_id: "m-silent".to_owned(),
            account_id: "acc-bell".to_owned(),
            from_email: "news@blog.dev".to_owned(),
            subject: "Weekly digest".to_owned(),
            category_id: "newsletter".to_owned(),
            category_name: "Newsletters".to_owned(),
            urgency: Urgency::Silent,
            ai_summary: None,
            extracted_otp: None,
            otp_confidence: 0.0,
            otp_action_hint: None,
            matched_pinned_silent_rule: false,
            received_at: 1_700_000_003,
            reply_capable: false,
        };
        let res3 = dispatch_bell_event(
            &storage,
            &sink,
            &policy,
            &regular_silent,
            "10:00",
            1_700_000_003,
        )
        .expect("dispatch silent");
        assert_eq!(res3, BellRouteOutcome::SuppressedSilent);
        assert_eq!(sink.items().len(), 1);
    }

    #[test]
    fn digest_persists_across_restart_defers_in_quiet_hours_and_flushes_aggregated()
     {
        let dir = TempDir::new().expect("tempdir");
        let db_path = dir.path().join("bell.db");
        let policy = NotificationPolicyDto {
            digest_interval_minutes: 30,
            digest_fixed_times: vec!["09:00".to_owned(), "14:00".to_owned()],
            quiet_hours_enabled: true,
            quiet_hours_start: "22:00".to_owned(),
            quiet_hours_end: "08:00".to_owned(),
            otp_bypass_quiet_hours: true,
            otp_bypass_silent: true,
            ..NotificationPolicyDto::default()
        };

        // Session 1: enqueue two digest items, then simulate daemon restart.
        {
            let storage = Storage::open(&db_path).expect("open db");
            seed_msg(&storage, "m-d1", 10);
            seed_msg(&storage, "m-d2", 11);
            let sink = CapturingSink::default();

            for (id, subj) in
                [("m-d1", "PR #101 Review"), ("m-d2", "PR #102 Merged")]
            {
                let evt = BellMailEvent {
                    message_id: id.to_owned(),
                    account_id: "acc-bell".to_owned(),
                    from_email: "notifications@github.com".to_owned(),
                    subject: subj.to_owned(),
                    category_id: "collab".to_owned(),
                    category_name: "工作通知".to_owned(),
                    urgency: Urgency::Digest,
                    ai_summary: None,
                    extracted_otp: None,
                    otp_confidence: 0.0,
                    otp_action_hint: None,
                    matched_pinned_silent_rule: false,
                    received_at: 1_700_000_000,
                    reply_capable: false,
                };
                let outcome = dispatch_bell_event(
                    &storage,
                    &sink,
                    &policy,
                    &evt,
                    "23:10",
                    1_700_000_000,
                )
                .expect("enqueue digest");
                assert!(matches!(
                    outcome,
                    BellRouteOutcome::QueuedDigest {
                        deferred_by_quiet_hours: true,
                        ..
                    }
                ));
            }
            assert!(sink.items().is_empty());
            assert_eq!(storage.count_pending_digest_items().expect("cnt"), 2);
        }

        // Session 2: reopen DB after restart; verify deferred during quiet hours,
        // then flushed cleanly at 09:00 fixed time into one concise summary.
        let mut reopened = Storage::open(&db_path).expect("reopen db");
        assert_eq!(reopened.count_pending_digest_items().expect("cnt"), 2);
        let sink = CapturingSink::default();

        let deferred = flush_digest_buffer_if_due(
            &mut reopened,
            &sink,
            &policy,
            "07:30",
            1_700_005_000,
            None,
            false,
        )
        .expect("quiet flush check");
        assert_eq!(
            deferred,
            DigestFlushOutcome::DeferredQuietHours { pending_count: 2 }
        );
        assert!(sink.items().is_empty());

        let flushed = flush_digest_buffer_if_due(
            &mut reopened,
            &sink,
            &policy,
            "09:00",
            1_700_000_600,
            None,
            false,
        )
        .expect("fixed time flush");
        assert!(matches!(
            flushed,
            DigestFlushOutcome::Flushed { item_count: 2, .. }
        ));
        assert_eq!(sink.items().len(), 1);
        assert!(sink.items()[0].title.contains("工作通知：新增 2 封"));
        assert_eq!(reopened.count_pending_digest_items().expect("flushed"), 0);
    }

    #[test]
    fn service_bell_and_digest_flush_never_hold_storage_lock_across_sink_send()
    {
        use std::sync::{Arc, Barrier};

        use crate::adapters::PlatformAdapters;
        use crate::approval::BatchedApprovalPolicy;
        use crate::service::{ServiceRuntimeInfo, TuulikService};

        #[derive(Debug)]
        struct BarrierSink {
            entered: Arc<Barrier>,
            release: Arc<Barrier>,
            sent: Mutex<Vec<NotificationPayload>>,
        }

        impl NotificationSink for BarrierSink {
            fn send(
                &self,
                payload: &NotificationPayload,
            ) -> Result<(), CoreError> {
                self.entered.wait();
                self.release.wait();
                self.sent.lock().expect("lock").push(payload.clone());
                Ok(())
            }
        }

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let sink = Arc::new(BarrierSink {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            sent: Mutex::new(Vec::new()),
        });
        let adapters = PlatformAdapters {
            notification_sink: sink.clone(),
            ..PlatformAdapters::headless_default()
        };
        let service = Arc::new(TuulikService::new(
            Storage::open_in_memory().expect("db"),
            adapters,
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        ));

        service
            .add_account(&NewAccount {
                id: "acc-lock".to_owned(),
                email: "lock@example.com".to_owned(),
                display_name: "Lock".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-lock".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .expect("acc");
        service
            .add_message(&NewMessage {
                id: "m-lock-1".to_owned(),
                account_id: "acc-lock".to_owned(),
                remote_uid: 1,
                thread_id: "thr-1".to_owned(),
                from_name: None,
                from_email: "vip@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                subject: "Urgent".to_owned(),
                snippet: "Body".to_owned(),
                body_text: "Body".to_owned(),
                category_id: "work".to_owned(),
                urgency: Urgency::Instant,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_000,
            })
            .expect("msg");

        // 1. Verify route_bell_notification drops Storage lock before sink.send().
        let svc_t1 = Arc::clone(&service);
        let t1 = std::thread::spawn(move || {
            let evt = BellMailEvent {
                message_id: "m-lock-1".to_owned(),
                account_id: "acc-lock".to_owned(),
                from_email: "vip@example.com".to_owned(),
                subject: "Urgent".to_owned(),
                category_id: "work".to_owned(),
                category_name: "重要工作".to_owned(),
                urgency: Urgency::Instant,
                ai_summary: None,
                extracted_otp: None,
                otp_confidence: 0.0,
                otp_action_hint: None,
                matched_pinned_silent_rule: false,
                received_at: 1_700_000_000,
                reply_capable: true,
            };
            svc_t1
                .route_bell_notification(&evt, "10:00")
                .expect("route instant")
        });

        // Wait until t1 is paused INSIDE sink.send(), then verify Storage is free!
        entered.wait();
        let _ = service
            .list_categories()
            .expect("storage must not deadlock");
        let _ = service
            .get_notification_policy()
            .expect("policy read must not deadlock");
        release.wait();
        assert!(matches!(
            t1.join().expect("join t1"),
            BellRouteOutcome::SentInstant { .. }
        ));

        // 2. Verify flush_digest_notifications_with_key also drops Storage lock
        //    before sink.send().
        let digest_evt = BellMailEvent {
            message_id: "m-lock-1".to_owned(),
            account_id: "acc-lock".to_owned(),
            from_email: "vip@example.com".to_owned(),
            subject: "Digest item".to_owned(),
            category_id: "collab".to_owned(),
            category_name: "工作通知".to_owned(),
            urgency: Urgency::Digest,
            ai_summary: None,
            extracted_otp: None,
            otp_confidence: 0.0,
            otp_action_hint: None,
            matched_pinned_silent_rule: false,
            received_at: 1_700_000_000,
            reply_capable: false,
        };
        service
            .route_bell_notification(&digest_evt, "10:00")
            .expect("enqueue digest");

        let svc_t2 = Arc::clone(&service);
        let t2 = std::thread::spawn(move || {
            svc_t2
                .flush_digest_notifications_with_key(
                    "09:00",
                    "2026-12-04 09:00",
                    None,
                    true,
                )
                .expect("flush digest")
        });

        entered.wait();
        let _ = service
            .list_categories()
            .expect("storage must remain unlocked");
        release.wait();
        assert!(matches!(
            t2.join().expect("join t2"),
            DigestFlushOutcome::Flushed { item_count: 1, .. }
        ));
        assert_eq!(service.count_pending_digest_items().expect("cnt"), 0);
        assert_eq!(sink.sent.lock().expect("lock").len(), 2);
    }

    #[test]
    fn compute_reply_capable_enforces_human_direct_mail_guards() {
        assert!(compute_reply_capable(
            "alice@example.com",
            None,
            Some("me@example.com"),
            false,
            false,
        ));
        assert!(compute_reply_capable(
            "bounce@mailer.example.com",
            Some("human@partner.io"),
            Some("me@example.com"),
            false,
            false,
        ));
        // Reject OTP, mailing list, self-sent, no-reply, and malformed addresses.
        assert!(!compute_reply_capable(
            "alice@example.com",
            None,
            Some("me@example.com"),
            false,
            true,
        ));
        assert!(!compute_reply_capable(
            "alice@example.com",
            None,
            Some("me@example.com"),
            true,
            false,
        ));
        assert!(!compute_reply_capable(
            "me@example.com",
            None,
            Some("ME@example.com"),
            false,
            false,
        ));
        assert!(!compute_reply_capable(
            "no-reply@service.test",
            None,
            Some("me@example.com"),
            false,
            false,
        ));
        assert!(!compute_reply_capable(
            "noreply+123@service.test",
            None,
            Some("me@example.com"),
            false,
            false,
        ));
        assert!(!compute_reply_capable(
            "invalid-email",
            None,
            None,
            false,
            false,
        ));
        assert!(!compute_reply_capable(
            "alice@bad..example.com",
            None,
            None,
            false,
            false,
        ));
    }
}
