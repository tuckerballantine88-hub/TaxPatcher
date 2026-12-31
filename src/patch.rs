//! TaxPackage: the `.taxpatch` declarative package format.
//!
//! A package is a single, bounded, UTF-8 JSON document. It contains no executable content, no
//! paths, no archive and no commands — only typed setting values that TaxShield re-validates
//! against the installed compatibility database, and a digest that detects corruption.
//!
//! The digest is **not** a signature and confers no trust. Imported content is untrusted data
//! even when it verifies: the only source of truth for a value's original state is the machine
//! it will run on, which is why restoration is always captured locally.

use crate::compat::{CompatDb, GameRecord};
use crate::model::{now_unix, SettingValue};
use crate::policy::Method;
use crate::vault::sha256_hex;
use serde::{Deserialize, Serialize};

pub const EXTENSION: &str = "taxpatch";
pub const FORMAT_TAG: &str = "taxpatcher.patch";
pub const FORMAT_VERSION: u32 = 1;
pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchSetting {
    pub id: String,
    pub value: SettingValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchGame {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
    /// Builds the author states the package was made for. Every build must be supported by the
    /// installed record; a package cannot widen what the database permits.
    pub builds: Vec<String>,
}

/// Hardware constraints may only narrow applicability, never relax it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchHardware {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_vram_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_ram_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor_hint: Option<String>,
}

/// Optional benchmark provenance. Imported numbers are context for the user, never evidence
/// TaxMemory may learn from: anyone can write a JSON file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchBenchmark {
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub average_fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_1pct_fps: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchPayload {
    pub game: PatchGame,
    /// Mechanisms this package claims to use; informational, and must all be permitted.
    #[serde(default)]
    pub mechanisms: Vec<String>,
    pub settings: Vec<PatchSetting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<PatchHardware>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub benchmark: Option<PatchBenchmark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_unix: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub format: String,
    pub version: u32,
    /// `sha256:<hex>` over the canonical serialisation of `payload`.
    pub digest: String,
    pub payload: PatchPayload,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedPatch {
    pub payload: PatchPayload,
    pub digest: String,
    /// Classification the installed database grants this record for the stated builds.
    pub record_id: String,
    pub notes: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("package exceeds the {MAX_BYTES} byte limit")]
    TooLarge,
    #[error("package is not valid JSON: {0}")]
    Json(String),
    #[error("not a TaxPatcher package (expected format '{FORMAT_TAG}')")]
    NotAPackage,
    #[error("package format version {0} is not supported (expected {FORMAT_VERSION})")]
    Version(u32),
    #[error("package digest does not match its content")]
    DigestMismatch,
    #[error("game '{0}' is not in the installed compatibility database")]
    UnknownGame(String),
    #[error("package declares no settings")]
    Empty,
    #[error("too many settings in one package (limit 64)")]
    TooManySettings,
    #[error("duplicate setting '{0}'")]
    DuplicateSetting(String),
    #[error("build '{build}' is not verified for this game")]
    BuildNotVerified { build: String },
    #[error("setting '{0}' is not declared by this game's record")]
    UnknownSetting(String),
    #[error("setting '{0}' is advisory only and cannot be applied from a package")]
    NotWritable(String),
    #[error("value {value} is outside the domain of setting '{id}'")]
    ValueOutOfDomain { id: String, value: String },
    #[error("mechanism '{0}' is not permitted")]
    MechanismNotPermitted(String),
    #[error("package contains a prohibited mechanism or executable content")]
    ProhibitedContent,
    #[error("game-specific packages are withheld for this record: {0}")]
    Withheld(String),
}

/// Canonical serialisation used for digests: `serde_json` orders object keys, so the same
/// payload always produces the same bytes.
pub fn canonical_json(payload: &PatchPayload) -> String {
    serde_json::to_string(payload).unwrap_or_default()
}

pub fn digest_of(payload: &PatchPayload) -> String {
    format!("sha256:{}", sha256_hex(canonical_json(payload).as_bytes()))
}

/// Serialises a payload into a sealed package document.
pub fn seal(payload: &PatchPayload) -> String {
    let envelope = Envelope {
        format: FORMAT_TAG.to_string(),
        version: FORMAT_VERSION,
        digest: digest_of(payload),
        payload: payload.clone(),
    };
    serde_json::to_string_pretty(&envelope).unwrap_or_default()
}

pub fn build_payload(
    record: &GameRecord,
    build: &str,
    settings: Vec<PatchSetting>,
    notes: Option<String>,
) -> PatchPayload {
    PatchPayload {
        game: PatchGame {
            id: record.id.clone(),
            store: Some(record.store.clone()),
            builds: vec![build.to_string()],
        },
        mechanisms: vec![Method::GameConfiguration.id().to_string()],
        settings,
        hardware: None,
        benchmark: None,
        notes,
        author: None,
        created_unix: Some(now_unix()),
    }
}

/// Parses and validates a package against the installed database. Deny-by-default: every
/// setting must be declared, writable, and inside its declared domain, for a verified build.
pub fn parse(text: &str, db: &CompatDb) -> Result<ValidatedPatch, PatchError> {
    if text.len() > MAX_BYTES {
        return Err(PatchError::TooLarge);
    }
    let envelope: Envelope = serde_json::from_str(text).map_err(|e| PatchError::Json(e.to_string()))?;

    if envelope.format != FORMAT_TAG {
        return Err(PatchError::NotAPackage);
    }
    if envelope.version != FORMAT_VERSION {
        return Err(PatchError::Version(envelope.version));
    }
    if envelope.digest != digest_of(&envelope.payload) {
        return Err(PatchError::DigestMismatch);
    }

    let payload = envelope.payload;
    if payload.settings.is_empty() {
        return Err(PatchError::Empty);
    }
    if payload.settings.len() > 64 {
        return Err(PatchError::TooManySettings);
    }

    // Reject anything that even describes a prohibited technique.
    for m in &payload.mechanisms {
        if m.trim().is_empty() {
            return Err(PatchError::MechanismNotPermitted(m.clone()));
        }
        Method::from_id(m).ok_or_else(|| PatchError::MechanismNotPermitted(m.clone()))?;
    }
    if payload.mechanisms.iter().any(|m| m.trim().is_empty()) {
        return Err(PatchError::ProhibitedContent);
    }

    let record = db
        .find(&payload.game.id)
        .ok_or_else(|| PatchError::UnknownGame(payload.game.id.clone()))?;
    if let Some(store) = &payload.game.store {
        if !store.eq_ignore_ascii_case(&record.store) {
            return Err(PatchError::UnknownGame(format!("{} ({store})", payload.game.id)));
        }
    }
    if payload.game.builds.is_empty() {
        return Err(PatchError::BuildNotVerified { build: "<none>".into() });
    }
    for build in &payload.game.builds {
        if !record.supports_build(build) {
            return Err(PatchError::BuildNotVerified { build: build.clone() });
        }
        if !record.capabilities(build).can_apply_game_settings {
            return Err(PatchError::Withheld(
                record.capabilities(build).reasons.join("; "),
            ));
        }
    }

    let mut seen: Vec<String> = Vec::new();
    for setting in &payload.settings {
        if seen.iter().any(|s| s.eq_ignore_ascii_case(&setting.id)) {
            return Err(PatchError::DuplicateSetting(setting.id.clone()));
        }
        seen.push(setting.id.clone());

        let spec = record
            .setting(&setting.id)
            .ok_or_else(|| PatchError::UnknownSetting(setting.id.clone()))?;
        if !spec.writable {
            return Err(PatchError::NotWritable(setting.id.clone()));
        }
        if !spec.kind.accepts(&setting.value) {
            return Err(PatchError::ValueOutOfDomain {
                id: setting.id.clone(),
                value: setting.value.label(),
            });
        }
    }

    Ok(ValidatedPatch {
        record_id: record.id.clone(),
        digest: envelope.digest,
        notes: payload.notes.iter().cloned().collect(),
        payload,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::{test_record, Classification};

    fn db_with(record: GameRecord) -> CompatDb {
        CompatDb {
            format_version: crate::compat::DB_FORMAT_VERSION,
            updated: "2026-01-01".into(),
            source: "test".into(),
            games: vec![record],
        }
    }

    #[test]
    fn round_trip_valid_package_is_accepted() {
        let record = test_record(Classification::Full, true, true);
        let db = db_with(record.clone());
        let payload = build_payload(
            &record,
            "1.0",
            vec![PatchSetting { id: "shadows".into(), value: SettingValue::Quality(1) }],
            None,
        );
        let text = seal(&payload);
        let parsed = parse(&text, &db).unwrap();
        assert_eq!(parsed.record_id, "fixture");
        assert_eq!(parsed.payload.settings.len(), 1);
    }

    #[test]
    fn tampered_package_is_rejected() {
        let record = test_record(Classification::Full, true, true);
        let db = db_with(record.clone());
        let payload = build_payload(
            &record,
            "1.0",
            vec![PatchSetting { id: "shadows".into(), value: SettingValue::Quality(1) }],
            None,
        );
        let sealed = seal(&payload);
        // Change one digit of one value without recomputing the digest. `seal` pretty-prints, so
        // the separator after the key is a colon and a space.
        let tampered = sealed.replacen("\"value\": 1", "\"value\": 0", 1);
        assert_ne!(sealed, tampered, "tamper step must change the document");
        assert!(matches!(parse(&tampered, &db), Err(PatchError::DigestMismatch)));
    }

    #[test]
    fn unknown_setting_is_rejected() {
        let record = test_record(Classification::Full, true, true);
        let db = db_with(record.clone());
        let payload = build_payload(
            &record,
            "1.0",
            vec![PatchSetting { id: "resolution".into(), value: SettingValue::Quality(0) }],
            None,
        );
        let text = seal(&payload);
        assert!(matches!(parse(&text, &db), Err(PatchError::UnknownSetting(_))));
    }

    #[test]
    fn out_of_domain_value_is_rejected() {
        let record = test_record(Classification::Full, true, true);
        let db = db_with(record.clone());
        let payload = build_payload(
            &record,
            "1.0",
            vec![PatchSetting { id: "shadows".into(), value: SettingValue::Quality(9) }],
            None,
        );
        let text = seal(&payload);
        assert!(matches!(parse(&text, &db), Err(PatchError::ValueOutOfDomain { .. })));
    }

    #[test]
    fn restricted_game_withholds_packages() {
        let record = test_record(Classification::Restricted, true, true);
        let db = db_with(record.clone());
        let payload = build_payload(
            &record,
            "1.0",
            vec![PatchSetting { id: "shadows".into(), value: SettingValue::Quality(1) }],
            None,
        );
        let text = seal(&payload);
        assert!(matches!(parse(&text, &db), Err(PatchError::Withheld(_))));
    }

    #[test]
    fn executable_mechanism_is_rejected() {
        let record = test_record(Classification::Full, true, true);
        let db = db_with(record.clone());
        let mut payload = build_payload(
            &record,
            "1.0",
            vec![PatchSetting { id: "shadows".into(), value: SettingValue::Quality(1) }],
            None,
        );
        payload.mechanisms = vec!["dll_injection".into()];
        let text = seal(&payload);
        assert!(matches!(parse(&text, &db), Err(PatchError::MechanismNotPermitted(_))));
    }

    #[test]
    fn oversized_package_is_rejected_before_parsing() {
        let record = test_record(Classification::Full, true, true);
        let db = db_with(record);
        let text = " ".repeat(MAX_BYTES + 1);
        assert!(matches!(parse(&text, &db), Err(PatchError::TooLarge)));
    }
}
