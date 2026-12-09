//! Non-destructive one-time migration from `v0.1.0-beta.1` (`tuulik-beta`)
//! into the unified Stable directory (`tuulik`).
//!
//! Strictly isolated from `tuulik-dev`: `AppChannel::Dev` and explicit
//! `--data-dir` / `TUULIK_DATA_DIR` overrides never trigger this migration.

use std::fs;
use std::path::Path;

use tuulik_core::{
    CREDENTIALS_FILE_NAME, CoreError, Storage, write_atomic_private,
};
use zeroize::Zeroizing;

use crate::lock::InstanceLock;
use crate::platform::keystore::{
    LEGACY_BETA_KEYRING_SERVICE, ROOT_KEY_FILE_NAME, ROOT_KEYRING_ACCOUNT,
    ROOT_KEYRING_SERVICE, read_keyring_root_secret, write_keyring_root_secret,
    write_root_key_file,
};
use crate::platform::{AppChannel, DesktopEnv, DesktopOs};

/// Marker file created in the Stable data directory once legacy beta migration
/// has completed or been permanently skipped.
pub const BETA_MIGRATION_SENTINEL: &str = ".migrated-from-beta";

const DB_FILE_NAME: &str = "tuulik.db";
const MIGRATING_DB_FILE_NAME: &str = "tuulik.db.migrating";
const ASSET_SUBDIRS: &[&str] = &["attachments", "laya"];

/// Outcome of probing or executing the one-time `tuulik-beta` -> `tuulik`
/// migration on Stable daemon startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BetaMigrationOutcome {
    NotApplicable,
    AlreadyCompleted,
    NoLegacyData,
    DeferredLegacyLocked,
    SkippedTargetHasData,
    SkippedLegacyEmpty,
    Migrated,
    Failed,
}

/// Migrate `v0.1.0-beta.1` (`tuulik-beta`) data into the canonical Stable
/// `data_dir` when eligible, without touching `tuulik-dev` or deleting legacy
/// files.
pub fn migrate_legacy_beta_if_needed(
    env: &DesktopEnv,
    data_dir: &Path,
) -> BetaMigrationOutcome {
    if env.channel != AppChannel::Stable {
        return BetaMigrationOutcome::NotApplicable;
    }
    if env.app_data_dir().as_deref() != Some(data_dir) {
        return BetaMigrationOutcome::NotApplicable;
    }
    let Some(legacy_beta_dir) = env.legacy_beta_data_dir() else {
        return BetaMigrationOutcome::NoLegacyData;
    };

    let outcome = migrate_legacy_beta_with_keychain(
        env,
        data_dir,
        &legacy_beta_dir,
        read_keyring_root_secret,
        write_keyring_root_secret,
    );
    if outcome == BetaMigrationOutcome::Migrated {
        tracing::info!(
            source = %legacy_beta_dir.display(),
            target = %data_dir.display(),
            "migrated legacy tuulik-beta data into unified Stable directory"
        );
    }
    outcome
}

fn migrate_legacy_beta_with_keychain<R, W>(
    env: &DesktopEnv,
    data_dir: &Path,
    legacy_beta_dir: &Path,
    load_legacy_keychain: R,
    store_stable_keychain: W,
) -> BetaMigrationOutcome
where
    R: FnOnce(&str, &str) -> Result<Option<Zeroizing<[u8; 32]>>, CoreError>,
    W: FnOnce(&str, &str, &[u8; 32]) -> Result<(), CoreError>,
{
    let sentinel_path = data_dir.join(BETA_MIGRATION_SENTINEL);
    if path_exists_or_symlink(&sentinel_path) {
        return BetaMigrationOutcome::AlreadyCompleted;
    }

    let Ok(legacy_dir_meta) = fs::symlink_metadata(legacy_beta_dir) else {
        return BetaMigrationOutcome::NoLegacyData;
    };
    if legacy_dir_meta.file_type().is_symlink() || !legacy_dir_meta.is_dir() {
        return BetaMigrationOutcome::NoLegacyData;
    }

    let legacy_db = legacy_beta_dir.join(DB_FILE_NAME);
    let Ok(legacy_db_meta) = fs::symlink_metadata(&legacy_db) else {
        return BetaMigrationOutcome::NoLegacyData;
    };
    if legacy_db_meta.file_type().is_symlink() || !legacy_db_meta.is_file() {
        return BetaMigrationOutcome::NoLegacyData;
    }

    if matches!(InstanceLock::is_active_lock_held(legacy_beta_dir), Ok(true)) {
        tracing::warn!(
            source = %legacy_beta_dir.display(),
            "deferring tuulik-beta migration while legacy daemon holds lock"
        );
        return BetaMigrationOutcome::DeferredLegacyLocked;
    }

    let target_db = data_dir.join(DB_FILE_NAME);
    let target_cred = data_dir.join(CREDENTIALS_FILE_NAME);
    if path_exists_or_symlink(&target_cred)
        || Storage::has_user_data(&target_db).unwrap_or(false)
    {
        write_sentinel(&sentinel_path, b"skipped: target has data\n");
        return BetaMigrationOutcome::SkippedTargetHasData;
    }

    let legacy_cred = legacy_beta_dir.join(CREDENTIALS_FILE_NAME);
    let legacy_has_cred = is_regular_non_symlink_file(&legacy_cred);
    let legacy_has_db = match Storage::has_user_data(&legacy_db) {
        Ok(has) => has,
        Err(err) => {
            tracing::warn!(
                error = %err,
                source = %legacy_db.display(),
                "failed inspecting legacy tuulik-beta database"
            );
            return BetaMigrationOutcome::Failed;
        }
    };
    if !legacy_has_cred && !legacy_has_db {
        write_sentinel(&sentinel_path, b"skipped: legacy empty\n");
        return BetaMigrationOutcome::SkippedLegacyEmpty;
    }

    let migrating_db = data_dir.join(MIGRATING_DB_FILE_NAME);
    if let Err(err) = Storage::export_consistent_copy(&legacy_db, &migrating_db)
    {
        tracing::warn!(
            error = %err,
            source = %legacy_db.display(),
            "failed exporting consistent copy of legacy tuulik-beta database"
        );
        let _ = fs::remove_file(&migrating_db);
        return BetaMigrationOutcome::Failed;
    }

    remove_sqlite_sidecars(data_dir);
    if fs::symlink_metadata(&target_db).is_ok()
        && let Err(err) = fs::remove_file(&target_db)
    {
        tracing::warn!(
            error = %err,
            target = %target_db.display(),
            "failed replacing empty target database before migration"
        );
        let _ = fs::remove_file(&migrating_db);
        return BetaMigrationOutcome::Failed;
    }
    if let Err(err) = fs::rename(&migrating_db, &target_db) {
        tracing::warn!(
            error = %err,
            target = %target_db.display(),
            "failed moving migrated database into Stable data directory"
        );
        let _ = fs::remove_file(&migrating_db);
        return BetaMigrationOutcome::Failed;
    }

    if legacy_has_cred && !path_exists_or_symlink(&target_cred) {
        migrate_credentials_and_root_key(
            env,
            data_dir,
            legacy_beta_dir,
            &legacy_cred,
            &target_cred,
            load_legacy_keychain,
            store_stable_keychain,
        );
    }

    for subdir in ASSET_SUBDIRS {
        let src_dir = legacy_beta_dir.join(subdir);
        let dst_dir = data_dir.join(subdir);
        if let Err(err) = copy_dir_non_destructive(&src_dir, &dst_dir) {
            tracing::warn!(
                error = %err,
                subdir,
                "partial asset copy during tuulik-beta migration"
            );
        }
    }

    write_sentinel(&sentinel_path, b"migrated\n");
    BetaMigrationOutcome::Migrated
}

fn migrate_credentials_and_root_key<R, W>(
    env: &DesktopEnv,
    data_dir: &Path,
    legacy_beta_dir: &Path,
    legacy_cred: &Path,
    target_cred: &Path,
    load_legacy_keychain: R,
    store_stable_keychain: W,
) where
    R: FnOnce(&str, &str) -> Result<Option<Zeroizing<[u8; 32]>>, CoreError>,
    W: FnOnce(&str, &str, &[u8; 32]) -> Result<(), CoreError>,
{
    match fs::read(legacy_cred) {
        Ok(bytes) => {
            let bytes = Zeroizing::new(bytes);
            if let Err(err) = write_atomic_private(target_cred, &bytes) {
                tracing::warn!(
                    error = %err,
                    "failed writing migrated device-credentials.enc"
                );
                return;
            }
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                "failed reading legacy device-credentials.enc"
            );
            return;
        }
    }

    let legacy_key_file = legacy_beta_dir.join(ROOT_KEY_FILE_NAME);
    let recovered_secret = if is_regular_non_symlink_file(&legacy_key_file) {
        read_32_byte_secret(&legacy_key_file)
    } else {
        match load_legacy_keychain(
            LEGACY_BETA_KEYRING_SERVICE,
            ROOT_KEYRING_ACCOUNT,
        ) {
            Ok(secret) => secret,
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "unable to read legacy tuulik.desktop.beta keychain secret"
                );
                None
            }
        }
    };

    let Some(secret) = recovered_secret else {
        tracing::warn!(
            "legacy tuulik-beta credentials migrated without root secret; reauthorization may be required"
        );
        return;
    };

    let target_key_file = data_dir.join(ROOT_KEY_FILE_NAME);
    if env.os == DesktopOs::MacOs && !env.macos_signed {
        if let Err(err) = write_root_key_file(&target_key_file, &secret) {
            tracing::warn!(
                error = %err,
                "failed writing migrated .root.key for ad-hoc macOS"
            );
        }
    } else if let Err(err) = store_stable_keychain(
        ROOT_KEYRING_SERVICE,
        ROOT_KEYRING_ACCOUNT,
        &secret,
    ) {
        tracing::warn!(
            error = %err,
            "failed storing migrated secret in OS keychain; falling back to .root.key"
        );
        if let Err(file_err) = write_root_key_file(&target_key_file, &secret) {
            tracing::warn!(
                error = %file_err,
                "fallback .root.key write also failed during migration"
            );
        }
    }
}

fn read_32_byte_secret(path: &Path) -> Option<Zeroizing<[u8; 32]>> {
    let raw = Zeroizing::new(fs::read(path).ok()?);
    if raw.len() != 32 {
        return None;
    }
    let mut out = Zeroizing::new([0_u8; 32]);
    out.copy_from_slice(&raw);
    Some(out)
}

fn copy_dir_non_destructive(src: &Path, dst: &Path) -> std::io::Result<()> {
    let Ok(src_meta) = fs::symlink_metadata(src) else {
        return Ok(());
    };
    if src_meta.file_type().is_symlink() || !src_meta.is_dir() {
        return Ok(());
    }
    if let Ok(dst_meta) = fs::symlink_metadata(dst)
        && dst_meta.file_type().is_symlink()
    {
        return Ok(());
    }
    fs::create_dir_all(dst)?;

    for entry_res in fs::read_dir(src)? {
        let entry = entry_res?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let Ok(meta) = fs::symlink_metadata(&src_path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_dir_non_destructive(&src_path, &dst_path)?;
        } else if meta.is_file() && !path_exists_or_symlink(&dst_path) {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

fn remove_sqlite_sidecars(data_dir: &Path) {
    for name in ["tuulik.db-wal", "tuulik.db-shm"] {
        let path = data_dir.join(name);
        if let Ok(meta) = fs::symlink_metadata(&path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            let _ = fs::remove_file(&path);
        }
    }
}

fn write_sentinel(path: &Path, body: &[u8]) {
    if let Err(err) = write_atomic_private(path, body) {
        tracing::warn!(
            error = %err,
            path = %path.display(),
            "failed writing beta migration sentinel"
        );
    }
}

fn path_exists_or_symlink(path: &Path) -> bool {
    path.exists() || fs::symlink_metadata(path).is_ok()
}

fn is_regular_non_symlink_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_file())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tempfile::tempdir;
    use tuulik_core::{
        AuthMode, BatchedApprovalPolicy, LazyCredentialStore,
        MAIL_CREDENTIAL_SERVICE, NewAccount, PlatformAdapters, SecretString,
        ServiceRuntimeInfo, SyncStatus, TuulikService,
    };

    use super::*;
    use crate::platform::keystore::FileRootKeyStore;

    fn stable_env(
        os: DesktopOs,
        home: &Path,
        macos_signed: bool,
    ) -> DesktopEnv {
        let mut env = DesktopEnv::for_test(os, AppChannel::Stable)
            .with_macos_signed(macos_signed);
        env.home = Some(home.to_path_buf());
        env.appdata = Some(home.join("AppData").join("Roaming"));
        env.xdg_config_home = Some(home.join(".config"));
        env
    }

    fn seed_legacy_beta_account(
        beta_dir: &Path,
        root_secret: &[u8; 32],
        aad_binding: &str,
        email: &str,
    ) {
        fs::create_dir_all(beta_dir).expect("mkdir beta");
        let storage =
            Storage::open(&beta_dir.join(DB_FILE_NAME)).expect("open beta db");
        let ks =
            Arc::new(FileRootKeyStore::new(beta_dir.join("tmp-only.root.key")));
        write_root_key_file(&beta_dir.join("tmp-only.root.key"), root_secret)
            .expect("write tmp key");
        let cred_store = Arc::new(LazyCredentialStore::new(
            beta_dir.join(CREDENTIALS_FILE_NAME),
            aad_binding.to_owned(),
            ks,
        ));
        cred_store
            .set(
                MAIL_CREDENTIAL_SERVICE,
                "acc-beta-1",
                &SecretString::new("super-app-password"),
            )
            .expect("store beta cred");
        let _ = fs::remove_file(beta_dir.join("tmp-only.root.key"));

        let svc = TuulikService::new(
            storage,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        );
        svc.add_account(&NewAccount {
            id: "acc-beta-1".to_owned(),
            email: email.to_owned(),
            display_name: "Beta User".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-beta-1".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("add beta account");

        fs::create_dir_all(beta_dir.join("attachments/msg-1"))
            .expect("mkdir attachments");
        fs::write(beta_dir.join("attachments/msg-1/note.txt"), b"hello")
            .expect("write attachment");
        fs::create_dir_all(beta_dir.join("laya")).expect("mkdir laya");
        fs::write(beta_dir.join("laya/install.json"), b"{}")
            .expect("write laya");
    }

    #[test]
    fn migrates_legacy_beta_wal_db_credentials_keychain_and_assets_once() {
        let tmp = tempdir().expect("tempdir");
        let env = stable_env(DesktopOs::MacOs, tmp.path(), false);
        let beta_dir = env.legacy_beta_data_dir().expect("beta dir");
        let stable_dir = env.app_data_dir().expect("stable dir");
        fs::create_dir_all(&stable_dir).expect("mkdir stable");

        // Pre-create an empty initialized target DB (matching first-open behavior).
        {
            let _empty = Storage::open(&stable_dir.join(DB_FILE_NAME))
                .expect("init empty target");
        }

        let beta_secret = [0x5A_u8; 32];
        let aad = "tuulik:user:local";
        seed_legacy_beta_account(
            &beta_dir,
            &beta_secret,
            aad,
            "migrated@example.com",
        );

        let outcome = migrate_legacy_beta_with_keychain(
            &env,
            &stable_dir,
            &beta_dir,
            |service, account| {
                assert_eq!(service, LEGACY_BETA_KEYRING_SERVICE);
                assert_eq!(account, ROOT_KEYRING_ACCOUNT);
                Ok(Some(Zeroizing::new(beta_secret)))
            },
            |_, _, _| panic!("ad-hoc macOS caches .root.key locally"),
        );
        assert_eq!(outcome, BetaMigrationOutcome::Migrated);
        assert!(stable_dir.join(BETA_MIGRATION_SENTINEL).is_file());
        assert!(stable_dir.join("attachments/msg-1/note.txt").is_file());
        assert!(stable_dir.join("laya/install.json").is_file());
        // Legacy directory remains untouched on disk.
        assert!(beta_dir.join(DB_FILE_NAME).is_file());
        assert!(beta_dir.join(CREDENTIALS_FILE_NAME).is_file());

        // Verify migrated DB has account and LazyCredentialStore decrypts secret.
        let migrated_storage =
            Storage::open(&stable_dir.join(DB_FILE_NAME)).expect("open target");
        let svc = TuulikService::new(
            migrated_storage,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        );
        let accounts = svc.list_accounts().expect("accounts");
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].email, "migrated@example.com");

        let ks =
            Arc::new(crate::platform::keystore::DesktopKeyStore::for_data_dir(
                env.clone(),
                stable_dir.clone(),
            ));
        let cred_store = LazyCredentialStore::new(
            stable_dir.join(CREDENTIALS_FILE_NAME),
            aad,
            ks,
        );
        let decrypted = cred_store
            .get(MAIL_CREDENTIAL_SERVICE, "acc-beta-1")
            .expect("decrypt")
            .expect("present");
        assert_eq!(decrypted.expose(), "super-app-password");

        // Second call hits sentinel immediately.
        let second = migrate_legacy_beta_with_keychain(
            &env,
            &stable_dir,
            &beta_dir,
            |_, _| panic!("sentinel must short-circuit"),
            |_, _, _| panic!("sentinel must short-circuit"),
        );
        assert_eq!(second, BetaMigrationOutcome::AlreadyCompleted);
    }

    #[test]
    fn skips_dev_channel_target_with_data_empty_beta_and_locked_beta() {
        let tmp = tempdir().expect("tempdir");
        let dev_env = stable_env(DesktopOs::MacOs, tmp.path(), false)
            .with_channel(AppChannel::Dev);
        let dev_dir = dev_env.app_data_dir().expect("dev dir");
        assert_eq!(
            migrate_legacy_beta_if_needed(&dev_env, &dev_dir),
            BetaMigrationOutcome::NotApplicable
        );

        let stable_env_v = stable_env(DesktopOs::Linux, tmp.path(), false);
        let beta_dir = stable_env_v.legacy_beta_data_dir().expect("beta dir");
        let stable_dir = stable_env_v.app_data_dir().expect("stable dir");
        fs::create_dir_all(&stable_dir).expect("mkdir stable");

        // Empty legacy beta -> SkippedLegacyEmpty + sentinel.
        fs::create_dir_all(&beta_dir).expect("mkdir beta");
        {
            let _empty_beta =
                Storage::open(&beta_dir.join(DB_FILE_NAME)).expect("open beta");
        }
        let empty_outcome = migrate_legacy_beta_with_keychain(
            &stable_env_v,
            &stable_dir,
            &beta_dir,
            |_, _| Ok(None),
            |_, _, _| Ok(()),
        );
        assert_eq!(empty_outcome, BetaMigrationOutcome::SkippedLegacyEmpty);
        assert!(stable_dir.join(BETA_MIGRATION_SENTINEL).is_file());

        // Reset sentinel and seed live lock on beta_dir -> DeferredLegacyLocked.
        fs::remove_file(stable_dir.join(BETA_MIGRATION_SENTINEL))
            .expect("rm sentinel");
        let beta_lock = InstanceLock::acquire(&beta_dir).expect("lock beta");
        let locked_outcome = migrate_legacy_beta_with_keychain(
            &stable_env_v,
            &stable_dir,
            &beta_dir,
            |_, _| Ok(None),
            |_, _, _| Ok(()),
        );
        assert_eq!(locked_outcome, BetaMigrationOutcome::DeferredLegacyLocked);
        assert!(!stable_dir.join(BETA_MIGRATION_SENTINEL).exists());
        drop(beta_lock);

        // Seed existing account on target -> SkippedTargetHasData.
        seed_legacy_beta_account(
            &stable_dir,
            &[0x11_u8; 32],
            "tuulik:user:local",
            "existing-stable@example.com",
        );
        seed_legacy_beta_account(
            &beta_dir,
            &[0x22_u8; 32],
            "tuulik:user:local",
            "beta-ignored@example.com",
        );
        let target_has_data = migrate_legacy_beta_with_keychain(
            &stable_env_v,
            &stable_dir,
            &beta_dir,
            |_, _| panic!("must not read legacy keychain"),
            |_, _, _| panic!("must not overwrite stable keychain"),
        );
        assert_eq!(target_has_data, BetaMigrationOutcome::SkippedTargetHasData);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_legacy_beta_dir() {
        let tmp = tempdir().expect("tempdir");
        let env = stable_env(DesktopOs::MacOs, tmp.path(), false);
        let real_dir = tmp.path().join("real-target");
        fs::create_dir_all(&real_dir).expect("mkdir real");
        let beta_link = env.legacy_beta_data_dir().expect("beta path");
        fs::create_dir_all(beta_link.parent().expect("parent"))
            .expect("mkdir app support");
        std::os::unix::fs::symlink(&real_dir, &beta_link).expect("symlink");
        let stable_dir = env.app_data_dir().expect("stable dir");
        fs::create_dir_all(&stable_dir).expect("mkdir stable");

        let outcome = migrate_legacy_beta_with_keychain(
            &env,
            &stable_dir,
            &beta_link,
            |_, _| Ok(None),
            |_, _, _| Ok(()),
        );
        assert_eq!(outcome, BetaMigrationOutcome::NoLegacyData);
    }
}
