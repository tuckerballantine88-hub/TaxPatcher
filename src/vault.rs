//! TaxVault and TaxRecovery: verified backups, transaction journals and conflict-aware restore.
//!
//! Every write is a transaction:
//!
//! ```text
//! begin ──► stage (copy target, record SHA-256) ──► write (durable temp + rename, verify)
//!                                                       │
//!                                     complete ─────────┘   or   fail (journal retained)
//! ```
//!
//! A crash at any point leaves a journal that [`Vault::pending_recovery`] can report. Restore
//! refuses to overwrite a target that changed after TaxPatcher wrote it: a later edit by the
//! user or another application is preserved and reported as a conflict, not silently discarded.

use crate::model::now_unix;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Individual configuration files are small; anything larger is refused rather than copied into
/// the vault where it could quietly consume a laptop's remaining disk space.
pub const MAX_BACKUP_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxState {
    /// Intent recorded; a step may or may not have been written before the process stopped.
    Open,
    Completed,
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub index: u32,
    pub target: String,
    pub setting_id: String,
    pub before: Option<String>,
    pub after: String,
    pub pre_sha256: String,
    pub post_sha256: Option<String>,
    pub backup_name: String,
    pub applied: bool,
    pub applied_unix: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transaction {
    pub format_version: u32,
    pub id: String,
    pub created_unix: u64,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// SHA-256 of the approved plan, binding the journal to what the user actually saw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_digest: Option<String>,
    pub state: TxState,
    pub steps: Vec<Step>,
    /// Number of files staged so far (backups are numbered in staging order).
    #[serde(default)]
    pub staged: u32,
    #[serde(default)]
    pub tool_version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StagedFile {
    pub target: PathBuf,
    pub backup_name: String,
    pub pre_sha256: String,
    pub pre_len: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    pub target: String,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestoreReport {
    pub transaction: String,
    pub restored: Vec<String>,
    pub conflicts: Vec<Conflict>,
    pub state: TxState,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Usage {
    pub transactions: u32,
    pub backup_bytes: u64,
    pub journal_bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("vault i/o failed: {0}")]
    Io(String),
    #[error("file is {0} bytes, above the {MAX_BACKUP_BYTES} byte limit")]
    TooLarge(u64),
    #[error("target changed since it was staged; refusing to overwrite: {0}")]
    TargetChanged(String),
    #[error("transaction not found: {0}")]
    NotFound(String),
    #[error("transaction has no applied step to restore")]
    NothingApplied,
    #[error("backup missing or its digest does not match: {0}")]
    BackupInvalid(String),
    #[error("journal is not valid: {0}")]
    Journal(String),
}

fn io(e: std::io::Error) -> VaultError {
    VaultError::Io(e.to_string())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub struct Vault {
    root: PathBuf,
}

impl Vault {
    /// Opens (and creates) the vault below `root`. Layout:
    ///
    /// ```text
    /// <root>/vault/tx/<tx id>/journal.json
    /// <root>/vault/tx/<tx id>/backup/000.bak
    /// ```
    pub fn open(root: &Path) -> Result<Vault, VaultError> {
        let vault_root = root.join("vault");
        fs::create_dir_all(vault_root.join("tx")).map_err(io)?;
        Ok(Vault { root: vault_root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn tx_dir(&self, id: &str) -> PathBuf {
        self.root.join("tx").join(id)
    }

    fn backup_dir(&self, id: &str) -> PathBuf {
        self.tx_dir(id).join("backup")
    }

    fn journal_path(&self, id: &str) -> PathBuf {
        self.tx_dir(id).join("journal.json")
    }

    fn save(&self, tx: &mut Transaction) -> Result<(), VaultError> {
        let dir = self.tx_dir(&tx.id);
        fs::create_dir_all(&dir).map_err(io)?;
        let text = serde_json::to_string_pretty(tx).map_err(|e| VaultError::Journal(e.to_string()))?;
        let path = self.journal_path(&tx.id);
        let tmp = dir.join("journal.json.tmp");
        {
            let mut f = fs::File::create(&tmp).map_err(io)?;
            f.write_all(text.as_bytes()).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        fs::rename(&tmp, &path).map_err(io)?;
        Ok(())
    }

    fn unique_id(&self) -> String {
        let base = now_unix();
        for n in 0..1000u32 {
            let id = format!("{base}-{:03}", n);
            if !self.tx_dir(&id).exists() {
                return id;
            }
        }
        format!("{base}-{}-overflow", std::process::id())
    }

    /// Records the intent before anything is touched, so an interrupted session is visible.
    pub fn begin(
        &self,
        label: &str,
        game_id: Option<&str>,
        build: Option<&str>,
        plan_digest: Option<&str>,
    ) -> Result<Transaction, VaultError> {
        let id = self.unique_id();
        fs::create_dir_all(self.backup_dir(&id)).map_err(io)?;
        let mut tx = Transaction {
            format_version: 1,
            id,
            created_unix: now_unix(),
            label: label.to_string(),
            game_id: game_id.map(|s| s.to_string()),
            build: build.map(|s| s.to_string()),
            plan_digest: plan_digest.map(|s| s.to_string()),
            state: TxState::Open,
            steps: Vec::new(),
            staged: 0,
            tool_version: crate::version().to_string(),
        };
        self.save(&mut tx)?;
        Ok(tx)
    }

    /// Copies `target` into the vault and returns its pre-change digest. The caller then writes
    /// through [`Vault::write`], which re-verifies that digest immediately before replacing it.
    pub fn stage(&self, tx: &mut Transaction, target: &Path) -> Result<StagedFile, VaultError> {
        let bytes = fs::read(target).map_err(io)?;
        if bytes.len() as u64 > MAX_BACKUP_BYTES {
            return Err(VaultError::TooLarge(bytes.len() as u64));
        }
        tx.staged += 1;
        let backup_name = format!("{:03}.bak", tx.staged);
        let path = self.backup_dir(&tx.id).join(&backup_name);
        fs::write(&path, &bytes).map_err(io)?;
        self.save(tx)?;
        Ok(StagedFile {
            target: target.to_path_buf(),
            backup_name,
            pre_sha256: sha256_hex(&bytes),
            pre_len: bytes.len() as u64,
        })
    }

    /// Durably replaces `staged.target` with `new_content`.
    ///
    /// Refuses when the file changed since staging, so a concurrent edit by the user, the game
    /// or another tool is never overwritten.
    pub fn write(
        &self,
        tx: &mut Transaction,
        staged: &StagedFile,
        setting_id: &str,
        before: Option<String>,
        after: &str,
        new_content: &str,
    ) -> Result<(), VaultError> {
        let current = fs::read(&staged.target).map_err(io)?;
        let current_sha = sha256_hex(&current);
        if current_sha != staged.pre_sha256 {
            return Err(VaultError::TargetChanged(staged.target.display().to_string()));
        }

        let parent = staged.target.parent().ok_or_else(|| {
            VaultError::Io("target has no parent directory".into())
        })?;
        let file_name = staged.target.file_name().and_then(|s| s.to_str()).ok_or_else(|| {
            VaultError::Io("target file name is not representable".into())
        })?;
        let tmp = parent.join(format!(".{file_name}.taxpatcher.tmp"));
        {
            let mut f = fs::File::create(&tmp).map_err(io)?;
            f.write_all(new_content.as_bytes()).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        fs::rename(&tmp, &staged.target).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            io(e)
        })?;

        let written = fs::read(&staged.target).map_err(io)?;
        let post_sha = sha256_hex(&written);

        tx.steps.push(Step {
            index: tx.steps.len() as u32,
            target: staged.target.display().to_string(),
            setting_id: setting_id.to_string(),
            before,
            after: after.to_string(),
            pre_sha256: staged.pre_sha256.clone(),
            post_sha256: Some(post_sha),
            backup_name: staged.backup_name.clone(),
            applied: true,
            applied_unix: Some(now_unix()),
        });
        self.save(tx)?;
        Ok(())
    }

    pub fn complete(&self, tx: &mut Transaction) -> Result<(), VaultError> {
        tx.state = TxState::Completed;
        self.save(tx)
    }

    pub fn fail(&self, tx: &mut Transaction) -> Result<(), VaultError> {
        tx.state = TxState::Failed;
        self.save(tx)
    }

    pub fn load(&self, id: &str) -> Result<Transaction, VaultError> {
        let path = self.journal_path(id);
        let text = fs::read_to_string(&path).map_err(|_| VaultError::NotFound(id.to_string()))?;
        serde_json::from_str(&text).map_err(|e| VaultError::Journal(e.to_string()))
    }

    /// All journals, newest first.
    pub fn list(&self) -> Vec<Transaction> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(self.root.join("tx")) else {
            return out;
        };
        for entry in entries.flatten() {
            let id = entry.file_name();
            let Some(id) = id.to_str() else { continue };
            if let Ok(tx) = self.load(id) {
                out.push(tx);
            }
        }
        out.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then_with(|| b.id.cmp(&a.id)));
        out
    }

    /// Sessions that were interrupted (journal open, or a step written without completion).
    pub fn pending_recovery(&self) -> Vec<Transaction> {
        self.list()
            .into_iter()
            .filter(|t| t.state == TxState::Open && !t.steps.is_empty())
            .collect()
    }

    /// Restores recorded pre-state. Targets modified after TaxPatcher's own write are reported
    /// as conflicts and left untouched unless `force` is set explicitly.
    pub fn restore(&self, id: &str, force: bool) -> Result<RestoreReport, VaultError> {
        let mut tx = self.load(id)?;
        if !tx.steps.iter().any(|s| s.applied) {
            return Err(VaultError::NothingApplied);
        }
        let mut restored = Vec::new();
        let mut conflicts = Vec::new();
        let to_restore: Vec<usize> = (0..tx.steps.len()).rev().collect();

        for i in to_restore {
            if !tx.steps[i].applied {
                continue;
            }
            let step = tx.steps[i].clone();
            let target = PathBuf::from(&step.target);
            let backup = self.backup_dir(&tx.id).join(&step.backup_name);
            let Ok(backup_bytes) = fs::read(&backup) else {
                conflicts.push(Conflict { target: step.target.clone(), reason: "backup_missing" });
                continue;
            };
            if sha256_hex(&backup_bytes) != step.pre_sha256 {
                conflicts.push(Conflict { target: step.target.clone(), reason: "backup_corrupt" });
                continue;
            }

            match fs::read(&target) {
                Ok(current) => {
                    let matches_post = step.post_sha256.as_deref() == Some(sha256_hex(&current).as_str());
                    if !matches_post && !force {
                        conflicts.push(Conflict { target: step.target.clone(), reason: "changed_after_apply" });
                        continue;
                    }
                }
                Err(_) => {
                    // Target was removed or moved after our write: restore the recorded pre-state
                    // only when the parent directory still exists.
                    let parent_ok = target.parent().is_some_and(|p| p.is_dir());
                    if !parent_ok {
                        conflicts.push(Conflict { target: step.target.clone(), reason: "target_missing" });
                        continue;
                    }
                }
            }

            fs::write(&target, &backup_bytes).map_err(io)?;
            let now_bytes = fs::read(&target).map_err(io)?;
            if sha256_hex(&now_bytes) != step.pre_sha256 {
                return Err(VaultError::BackupInvalid(step.target.clone()));
            }
            tx.steps[i].applied = false;
            restored.push(step.target.clone());
            self.save(&mut tx)?;
        }

        tx.state = if conflicts.is_empty() { TxState::RolledBack } else { tx.state };
        self.save(&mut tx)?;
        Ok(RestoreReport { transaction: tx.id, restored, conflicts, state: tx.state })
    }

    pub fn usage(&self) -> Usage {
        let mut backup_bytes = 0u64;
        let mut journal_bytes = 0u64;
        let mut count = 0u32;
        let Ok(entries) = fs::read_dir(self.root.join("tx")) else {
            return Usage { transactions: 0, backup_bytes: 0, journal_bytes: 0 };
        };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            count += 1;
            if let Ok(files) = fs::read_dir(entry.path().join("backup")) {
                for f in files.flatten() {
                    backup_bytes += f.metadata().map(|m| m.len()).unwrap_or(0);
                }
            }
            journal_bytes += fs::metadata(entry.path().join("journal.json")).map(|m| m.len()).unwrap_or(0);
        }
        Usage { transactions: count, backup_bytes, journal_bytes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "taxpatcher-vault-{}-{}-{name}",
            std::process::id(),
            now_unix()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_then_restore_round_trip() {
        let root = temp_root("roundtrip");
        let vault = Vault::open(&root).unwrap();
        let target = root.join("graphics.ini");
        fs::write(&target, "Shadows=3\n").unwrap();

        let mut tx = vault.begin("test", Some("fixture"), Some("1.0"), Some("digest")).unwrap();
        let staged = vault.stage(&mut tx, &target).unwrap();
        vault
            .write(&mut tx, &staged, "shadows", Some("3".into()), "1", "Shadows=1\n")
            .unwrap();
        vault.complete(&mut tx).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "Shadows=1\n");

        let report = vault.restore(&tx.id, false).unwrap();
        assert_eq!(report.restored.len(), 1);
        assert!(report.conflicts.is_empty());
        assert_eq!(fs::read_to_string(&target).unwrap(), "Shadows=3\n");
        assert_eq!(report.state, TxState::RolledBack);
    }

    #[test]
    fn restore_refuses_to_discard_a_later_edit() {
        let root = temp_root("conflict");
        let vault = Vault::open(&root).unwrap();
        let target = root.join("graphics.ini");
        fs::write(&target, "Shadows=3\n").unwrap();

        let mut tx = vault.begin("test", None, None, None).unwrap();
        let staged = vault.stage(&mut tx, &target).unwrap();
        vault.write(&mut tx, &staged, "shadows", None, "1", "Shadows=1\n").unwrap();
        vault.complete(&mut tx).unwrap();

        fs::write(&target, "Shadows=1\nResolution=1920x1080\n").unwrap();
        let report = vault.restore(&tx.id, false).unwrap();
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.conflicts[0].reason, "changed_after_apply");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "Shadows=1\nResolution=1920x1080\n"
        );
    }

    #[test]
    fn staging_refuses_silent_overwrite() {
        let root = temp_root("changed");
        let vault = Vault::open(&root).unwrap();
        let target = root.join("graphics.ini");
        fs::write(&target, "A=1\n").unwrap();
        let mut tx = vault.begin("test", None, None, None).unwrap();
        let staged = vault.stage(&mut tx, &target).unwrap();
        fs::write(&target, "A=2\n").unwrap();
        let err = vault
            .write(&mut tx, &staged, "a", None, "3", "A=3\n")
            .unwrap_err();
        assert!(matches!(err, VaultError::TargetChanged(_)));
    }

    #[test]
    fn interrupted_session_is_reported() {
        let root = temp_root("recovery");
        let vault = Vault::open(&root).unwrap();
        let target = root.join("graphics.ini");
        fs::write(&target, "A=1\n").unwrap();
        let mut tx = vault.begin("test", None, None, None).unwrap();
        let staged = vault.stage(&mut tx, &target).unwrap();
        vault.write(&mut tx, &staged, "a", None, "2", "A=2\n").unwrap();
        // deliberately not completed: the process "crashed" here
        let pending = vault.pending_recovery();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, tx.id);
    }
}
