//! Signed, offline compatibility-database updates.
//!
//! An update is a signed envelope around a complete compatibility database. It is untrusted
//! input until the signature verifies against the pinned key, the schema matches, its version is
//! above the installed floor, every record validates, and every mechanism it relies on names an
//! adapter this build actually contains. Activation is staged: the current snapshot is kept as
//! `previous.json` before the new one replaces `active.json`.
//!
//! The pinned key below is a development key: it is RFC 8032 test vector 1, whose seed is public.
//! Replace it with the project's release key (generate one with `taxpatch db keygen`) before
//! distributing signed updates to other people.

use crate::compat::CompatDb;
use crate::model::now_unix;
use crate::policy::Method;
use crate::vault::sha256_hex;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const UPDATE_FORMAT: &str = "taxpatcher.dbupdate";
pub const UPDATE_SCHEMA: u32 = 1;
pub const MAX_UPDATE_BYTES: usize = 8 * 1024 * 1024;

/// Development verification key (RFC 8032 test vector 1). See the module note.
pub const PINNED_PUBLIC_KEY_HEX: &str =
    "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

/// Mechanisms this build has a real adapter for. An update that relies on anything else is
/// refused rather than accepted and quietly ignored.
pub const IMPLEMENTED_METHODS: &[Method] = &[
    Method::GameConfiguration,
    Method::WindowsPreference,
    Method::Benchmark,
    Method::Capture,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdatePayload {
    pub schema: u32,
    /// Must be strictly greater than the installed database version.
    pub version: u32,
    pub issued: String,
    /// Mechanism identifiers the records in this update rely on.
    pub mechanisms: Vec<String>,
    pub db: CompatDb,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedUpdate {
    pub format: String,
    pub payload: UpdatePayload,
    /// Hex-encoded Ed25519 signature over the canonical payload bytes.
    pub signature: String,
}

#[derive(Debug, thiserror::Error)]
pub enum DbUpdateError {
    #[error("update is not valid JSON: {0}")]
    Json(String),
    #[error("file exceeds the {MAX_UPDATE_BYTES} byte limit")]
    TooLarge,
    #[error("unexpected format '{0}' (expected '{UPDATE_FORMAT}')")]
    Format(String),
    #[error("schema {0} is not supported (expected {UPDATE_SCHEMA})")]
    Schema(u32),
    #[error("signature is malformed")]
    BadSignature,
    #[error("pinned public key is malformed")]
    BadKey,
    #[error("signature does not verify against the pinned key")]
    SignatureRejected,
    #[error("database is invalid: {0}")]
    InvalidDb(String),
    #[error("mechanism '{0}' is not a known mechanism")]
    UnknownMechanism(String),
    #[error("mechanism '{0}' has no adapter in this build; the update is refused")]
    UnimplementedMechanism(String),
    #[error("update version {offered} is not above the installed version {installed}")]
    VersionFloor { installed: u32, offered: u32 },
    #[error("storage failed: {0}")]
    Io(String),
}

fn io(e: std::io::Error) -> DbUpdateError {
    DbUpdateError::Io(e.to_string())
}

pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(text.len() / 2);
    for pair in bytes.chunks(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
    }
    Some(out)
}

/// Deterministic bytes the signature covers: compact JSON with fields in declaration order.
pub fn canonical(payload: &UpdatePayload) -> String {
    serde_json::to_string(payload).unwrap_or_default()
}

pub fn sign(payload: &UpdatePayload, seed: &[u8; 32]) -> SignedUpdate {
    let key = SigningKey::from_bytes(seed);
    let signature = key.sign(canonical(payload).as_bytes());
    SignedUpdate {
        format: UPDATE_FORMAT.to_string(),
        payload: payload.clone(),
        signature: encode_hex(&signature.to_bytes()),
    }
}

pub fn public_key_hex(seed: &[u8; 32]) -> String {
    encode_hex(SigningKey::from_bytes(seed).verifying_key().as_bytes())
}

/// Verifies a signed update against the pinned key and checks everything that does not depend
/// on installed state (schema, record validity, mechanism availability).
pub fn verify(text: &str, pinned_hex: &str) -> Result<UpdatePayload, DbUpdateError> {
    if text.len() > MAX_UPDATE_BYTES {
        return Err(DbUpdateError::TooLarge);
    }
    let signed: SignedUpdate =
        serde_json::from_str(text).map_err(|e| DbUpdateError::Json(e.to_string()))?;
    if signed.format != UPDATE_FORMAT {
        return Err(DbUpdateError::Format(signed.format));
    }
    if signed.payload.schema != UPDATE_SCHEMA {
        return Err(DbUpdateError::Schema(signed.payload.schema));
    }
    if signed.payload.version == 0 || signed.payload.issued.trim().is_empty() {
        return Err(DbUpdateError::Json(
            "version must be at least 1 and issued must be set".into(),
        ));
    }

    let key_bytes = decode_hex(pinned_hex).ok_or(DbUpdateError::BadKey)?;
    let key_array: [u8; 32] = key_bytes
        .as_slice()
        .try_into()
        .map_err(|_| DbUpdateError::BadKey)?;
    let key = VerifyingKey::from_bytes(&key_array).map_err(|_| DbUpdateError::BadKey)?;

    let sig_bytes = decode_hex(&signed.signature).ok_or(DbUpdateError::BadSignature)?;
    let sig_array: [u8; 64] = sig_bytes
        .as_slice()
        .try_into()
        .map_err(|_| DbUpdateError::BadSignature)?;
    let signature = Signature::from_bytes(&sig_array);

    key.verify_strict(canonical(&signed.payload).as_bytes(), &signature)
        .map_err(|_| DbUpdateError::SignatureRejected)?;

    signed.payload.db.validate().map_err(|e| DbUpdateError::InvalidDb(e.to_string()))?;
    check_mechanisms(&signed.payload)?;
    Ok(signed.payload)
}

pub fn check_mechanisms(payload: &UpdatePayload) -> Result<(), DbUpdateError> {
    for id in &payload.mechanisms {
        let method = Method::from_id(id)
            .ok_or_else(|| DbUpdateError::UnknownMechanism(id.clone()))?;
        if !IMPLEMENTED_METHODS.contains(&method) {
            return Err(DbUpdateError::UnimplementedMechanism(id.clone()));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Record diff
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordChange {
    pub id: String,
    pub title: String,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DbDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<RecordChange>,
}

impl DbDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

pub fn diff(old: &CompatDb, new: &CompatDb) -> DbDiff {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();

    for candidate in &new.games {
        match old.find(&candidate.id) {
            None => added.push(candidate.id.clone()),
            Some(previous) => {
                let mut changes = Vec::new();
                if previous.classification != candidate.classification {
                    changes.push(format!(
                        "classification {} -> {}",
                        previous.classification.label(),
                        candidate.classification.label()
                    ));
                }
                if previous.builds != candidate.builds {
                    changes.push(format!(
                        "verified builds {:?} -> {:?}",
                        previous.builds, candidate.builds
                    ));
                }
                for flag in [
                    ("capture", previous.capture_allowed, candidate.capture_allowed),
                    ("overlay", previous.overlay_allowed, candidate.overlay_allowed),
                    ("benchmark", previous.benchmark_allowed, candidate.benchmark_allowed),
                    ("monitoring", previous.monitoring_allowed, candidate.monitoring_allowed),
                ] {
                    if flag.1 != flag.2 {
                        changes.push(format!("{} allowed {} -> {}", flag.0, flag.1, flag.2));
                    }
                }
                let old_keys: Vec<&str> = previous.settings.iter().map(|s| s.key.as_str()).collect();
                let new_keys: Vec<&str> = candidate.settings.iter().map(|s| s.key.as_str()).collect();
                for key in &new_keys {
                    if !old_keys.contains(key) {
                        changes.push(format!("setting '{key}' added"));
                    }
                }
                for key in &old_keys {
                    if !new_keys.contains(key) {
                        changes.push(format!("setting '{key}' removed"));
                    }
                }
                if !changes.is_empty() {
                    changed.push(RecordChange {
                        id: candidate.id.clone(),
                        title: candidate.title.clone(),
                        changes,
                    });
                }
            }
        }
    }
    for previous in &old.games {
        if new.find(&previous.id).is_none() {
            removed.push(previous.id.clone());
        }
    }
    DbDiff { added, removed, changed }
}

pub fn render_diff(diff: &DbDiff) -> String {
    let mut out = String::new();
    if diff.is_empty() {
        out.push_str("No record changes.\n");
        return out;
    }
    for id in &diff.added {
        out.push_str(&format!("+ record added: {id}\n"));
    }
    for id in &diff.removed {
        out.push_str(&format!("- record removed: {id}\n"));
    }
    for change in &diff.changed {
        out.push_str(&format!("~ {} ({})\n", change.id, change.title));
        for detail in &change.changes {
            out.push_str(&format!("    {detail}\n"));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Staged store
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DbState {
    pub installed_version: u32,
    pub installed_sha256: String,
    pub activated_unix: u64,
    pub has_previous: bool,
}

pub struct DbStore {
    root: PathBuf,
}

impl DbStore {
    /// Layout: `<root>/compat/active.json`, `previous.json`, `state.json`.
    pub fn open(root: &Path) -> Result<DbStore, DbUpdateError> {
        let dir = root.join("compat");
        fs::create_dir_all(&dir).map_err(io)?;
        Ok(DbStore { root: dir })
    }

    pub fn dir(&self) -> &Path {
        &self.root
    }

    pub fn state(&self) -> Option<DbState> {
        let text = fs::read_to_string(self.root.join("state.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn active(&self) -> Option<CompatDb> {
        CompatDb::load(&self.root.join("active.json")).ok()
    }

    /// Stages the new snapshot beside the active one, activates it by rename, and updates the
    /// state file. The previous active snapshot is kept as `previous.json`.
    pub fn activate(&self, payload: &UpdatePayload) -> Result<DbState, DbUpdateError> {
        let installed = self.state().map(|s| s.installed_version).unwrap_or(0);
        if payload.version <= installed {
            return Err(DbUpdateError::VersionFloor {
                installed,
                offered: payload.version,
            });
        }
        let body = serde_json::to_string_pretty(&payload.db).map_err(|e| DbUpdateError::Json(e.to_string()))?;
        let staged = self.root.join("active.json.staged");
        {
            let mut f = fs::File::create(&staged).map_err(io)?;
            f.write_all(body.as_bytes()).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        let active = self.root.join("active.json");
        let previous = self.root.join("previous.json");
        let mut has_previous = false;
        if active.exists() {
            fs::copy(&active, &previous).map_err(io)?;
            has_previous = true;
        }
        fs::rename(&staged, &active).map_err(io)?;

        let state = DbState {
            installed_version: payload.version,
            installed_sha256: sha256_hex(body.as_bytes()),
            activated_unix: now_unix(),
            has_previous,
        };
        let state_text =
            serde_json::to_string_pretty(&state).map_err(|e| DbUpdateError::Json(e.to_string()))?;
        let state_staged = self.root.join("state.json.staged");
        {
            let mut f = fs::File::create(&state_staged).map_err(io)?;
            f.write_all(state_text.as_bytes()).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        fs::rename(&state_staged, self.root.join("state.json")).map_err(io)?;
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::{Classification, CompatDb};
    use crate::vault::sha256_hex;

    // RFC 8032 test vector 1 seed; its public key is PINNED_PUBLIC_KEY_HEX.
    const SEED: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
        0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
    ];

    fn db_with(extra: Option<&str>) -> CompatDb {
        let mut db = CompatDb::parse(include_str!("../compatibility/compat.json")).unwrap();
        db.updated = "2026-09-20".into();
        db.source = "update".into();
        if let Some(id) = extra {
            db.games.push(crate::compat::GameRecord {
                id: id.into(),
                title: "Extra".into(),
                store: "manual".into(),
                builds: vec!["1.0".into()],
                classification: Classification::Generic,
                anticheat: None,
                config: None,
                settings: vec![],
                evidence: vec![],
                requirements: Default::default(),
                capture_allowed: false,
                overlay_allowed: false,
                benchmark_allowed: true,
                monitoring_allowed: true,
                notes: vec![],
            });
        }
        db
    }

    fn payload(db: CompatDb, version: u32) -> UpdatePayload {
        UpdatePayload {
            schema: UPDATE_SCHEMA,
            version,
            issued: "2026-09-20".into(),
            mechanisms: vec!["game_configuration".into()],
            db,
        }
    }

    #[test]
    fn pinned_key_matches_the_test_seed() {
        assert_eq!(public_key_hex(&SEED), PINNED_PUBLIC_KEY_HEX);
    }

    #[test]
    fn signed_update_verifies_and_tampering_is_rejected() {
        let signed = sign(&payload(db_with(Some("extra")), 2), &SEED);
        let text = serde_json::to_string(&signed).unwrap();
        let verified = verify(&text, PINNED_PUBLIC_KEY_HEX).unwrap();
        assert_eq!(verified.version, 2);
        assert!(verified.db.find("extra").is_some());

        // Tamper with a field outside the signature.
        let tampered = text.replacen("\"version\":2", "\"version\":3", 1);
        assert_ne!(text, tampered);
        assert!(matches!(
            verify(&tampered, PINNED_PUBLIC_KEY_HEX),
            Err(DbUpdateError::SignatureRejected)
        ));
    }

    #[test]
    fn wrong_key_is_rejected() {
        let signed = sign(&payload(db_with(None), 2), &SEED);
        let text = serde_json::to_string(&signed).unwrap();
        let other = public_key_hex(&[7u8; 32]);
        assert!(matches!(verify(&text, &other), Err(DbUpdateError::SignatureRejected)));
    }

    #[test]
    fn unimplemented_and_unknown_mechanisms_are_refused() {
        let mut p = payload(db_with(None), 2);
        p.mechanisms = vec!["overlay".into()];
        assert!(matches!(
            check_mechanisms(&p),
            Err(DbUpdateError::UnimplementedMechanism(_))
        ));
        p.mechanisms = vec!["dll_injection".into()];
        assert!(matches!(check_mechanisms(&p), Err(DbUpdateError::UnknownMechanism(_))));
        let signed = sign(&p, &SEED);
        let text = serde_json::to_string(&signed).unwrap();
        assert!(verify(&text, PINNED_PUBLIC_KEY_HEX).is_err());
    }

    #[test]
    fn diff_lists_added_removed_and_changed_records() {
        let old = db_with(None);
        let mut new = db_with(Some("extra"));
        new.games.retain(|g| g.id != "fortnite");
        if let Some(record) = new.games.iter_mut().find(|g| g.id == "cyberpunk-2077") {
            record.classification = Classification::Full;
        }
        let d = diff(&old, &new);
        assert!(d.added.contains(&"extra".to_string()));
        assert!(d.removed.contains(&"fortnite".to_string()));
        assert!(d.changed.iter().any(|c| c.id == "cyberpunk-2077"));
        let rendered = render_diff(&d);
        assert!(rendered.contains("+ record added: extra"));
        assert!(rendered.contains("- record removed: fortnite"));
    }

    #[test]
    fn activation_respects_the_version_floor_and_keeps_a_snapshot() {
        let root = std::env::temp_dir().join(format!(
            "tp-dbupdate-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let store = DbStore::open(&root).unwrap();
        let first = store.activate(&payload(db_with(None), 5)).unwrap();
        assert_eq!(first.installed_version, 5);
        assert!(!first.has_previous);

        let second = store.activate(&payload(db_with(Some("extra")), 6)).unwrap();
        assert_eq!(second.installed_version, 6);
        assert!(second.has_previous);
        assert!(store.dir().join("previous.json").exists());
        assert!(store.active().unwrap().find("extra").is_some());

        // Same version again, and an older one, are both refused by the floor.
        assert!(matches!(
            store.activate(&payload(db_with(None), 6)),
            Err(DbUpdateError::VersionFloor { installed: 6, offered: 6 })
        ));
        assert!(matches!(
            store.activate(&payload(db_with(None), 4)),
            Err(DbUpdateError::VersionFloor { installed: 6, offered: 4 })
        ));

        let hash = sha256_hex(&fs::read(store.dir().join("active.json")).unwrap());
        assert_eq!(second.installed_sha256, hash);
        let _ = fs::remove_dir_all(&root);
    }
}
