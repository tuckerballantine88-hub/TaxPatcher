//! TaxScore: the bundled, versioned, offline compatibility database.
//!
//! A record describes what is *permitted* for a game build, and what evidence supports that
//! permission. Classification is a statement about verified capability, never about expected
//! frame rate. Unknown builds lose every game-specific permission; they do not inherit them.

use crate::model::{SettingSpec, SettingValue};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Largest database accepted from disk. The bundled file is a few hundred kilobytes; the cap
/// exists so a corrupted or hostile file cannot exhaust memory during parsing.
pub const MAX_DB_BYTES: usize = 4 * 1024 * 1024;
pub const DB_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Classification {
    /// Verified, game-specific optimization methods are available.
    Full,
    /// A limited set of verified game-specific methods is available.
    Partial,
    /// Only verified general system or driver optimization is available.
    Generic,
    /// Game-specific optimization is blocked: compatibility or safety could not be established.
    Restricted,
}

impl Classification {
    pub fn allows_game_specific(self) -> bool {
        matches!(self, Classification::Full | Classification::Partial)
    }

    pub fn label(self) -> &'static str {
        match self {
            Classification::Full => "Full Support",
            Classification::Partial => "Partial Support",
            Classification::Generic => "Generic Support",
            Classification::Restricted => "Restricted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFormat {
    Ini,
}

/// Where a game keeps its documented, user-editable graphics configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigLayout {
    /// Path relative to the game's install root. Absolute paths, `..` and drive letters are
    /// rejected: a record may only point inside the game it describes.
    pub relative_path: String,
    pub format: ConfigFormat,
    pub section: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareRequirements {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_dedicated_vram_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_system_ram_mb: Option<u64>,
    /// Lowercase feature tokens, e.g. `avx2`, `dx12`, `vulkan`.
    #[serde(default)]
    pub required_features: Vec<String>,
    /// Minimum Direct3D feature level, e.g. `12_1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_feature_level: Option<String>,
}

impl Default for HardwareRequirements {
    fn default() -> Self {
        HardwareRequirements {
            min_dedicated_vram_mb: None,
            min_system_ram_mb: None,
            required_features: Vec::new(),
            min_feature_level: None,
        }
    }
}

/// One supporting reference for a record. `verified` means a maintainer reproduced the
/// described behaviour on the stated build; it is never set by tooling automatically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRef {
    pub note: String,
    pub date: String,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameRecord {
    pub id: String,
    pub title: String,
    pub store: String,
    /// Accepted build identifiers. `*` accepts any build (and therefore grants no build-specific
    /// confidence); a trailing `.*` accepts a version line.
    pub builds: Vec<String>,
    pub classification: Classification,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anticheat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ConfigLayout>,
    #[serde(default)]
    pub settings: Vec<SettingSpec>,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
    #[serde(default)]
    pub requirements: HardwareRequirements,
    /// Independent permissions. A game may permit settings edits while prohibiting capture.
    #[serde(default)]
    pub capture_allowed: bool,
    #[serde(default)]
    pub overlay_allowed: bool,
    #[serde(default)]
    pub benchmark_allowed: bool,
    #[serde(default)]
    pub monitoring_allowed: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl GameRecord {
    pub fn setting(&self, id: &str) -> Option<&SettingSpec> {
        self.settings.iter().find(|s| s.id.eq_ignore_ascii_case(id))
    }

    /// Build match. Exact identifiers match exactly; `x.*` matches a version line; `*` matches
    /// everything and is only appropriate for records that make no build-specific claim.
    pub fn supports_build(&self, build: &str) -> bool {
        let build = build.trim();
        self.builds.iter().any(|b| {
            let b = b.trim();
            b == "*"
                || b.eq_ignore_ascii_case(build)
                || b.strip_suffix(".*").is_some_and(|prefix| {
                    build.eq_ignore_ascii_case(prefix)
                        || build
                            .strip_prefix(prefix)
                            .is_some_and(|rest| rest.starts_with('.'))
                })
        })
    }

    fn has_verified_evidence(&self) -> bool {
        self.evidence.iter().any(|e| e.verified)
    }

    /// Effective permissions for a specific build. Fail-closed: anything not positively
    /// established is denied.
    pub fn capabilities(&self, build: &str) -> Capabilities {
        let build_supported = self.supports_build(build);
        let mut reasons = Vec::new();
        let mut classification = self.classification;

        if !build_supported {
            reasons.push(format!(
                "build '{build}' is not in the verified set {:?}; game-specific methods are withdrawn",
                self.builds
            ));
            if classification.allows_game_specific() {
                classification = Classification::Generic;
            }
        }

        let has_config = self.config.is_some();
        let writable = self.settings.iter().any(|s| s.writable);
        let specs_valid = writable && !self.settings.is_empty();

        if !has_config && classification.allows_game_specific() {
            reasons.push("no documented configuration layout is declared".into());
            classification = Classification::Generic;
        }
        if classification.allows_game_specific() && !specs_valid {
            reasons.push("no writable setting is declared".into());
            classification = Classification::Generic;
        }
        if classification.allows_game_specific() && !self.has_verified_evidence() {
            reasons.push("recorded evidence has not been verified; game-specific methods are withheld".into());
            classification = Classification::Generic;
        }

        let can_write = classification.allows_game_specific() && has_config && specs_valid;

        Capabilities {
            classification,
            build_supported,
            can_apply_game_settings: can_write,
            can_monitor: self.monitoring_allowed && build_supported,
            can_capture: self.capture_allowed && build_supported,
            can_overlay: self.overlay_allowed && build_supported,
            can_benchmark: self.benchmark_allowed && build_supported,
            reasons,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub classification: Classification,
    pub build_supported: bool,
    pub can_apply_game_settings: bool,
    pub can_monitor: bool,
    pub can_capture: bool,
    pub can_overlay: bool,
    pub can_benchmark: bool,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatDb {
    pub format_version: u32,
    pub updated: String,
    /// Provenance of the database itself; `bundled` for the shipped snapshot.
    pub source: String,
    pub games: Vec<GameRecord>,
}

#[derive(Debug, thiserror::Error)]
pub enum CompatError {
    #[error("compatibility database exceeds the {MAX_DB_BYTES} byte limit")]
    TooLarge,
    #[error("compatibility database is not valid JSON: {0}")]
    Json(String),
    #[error("compatibility database format version {0} is not supported (expected {DB_FORMAT_VERSION})")]
    Version(u32),
    #[error("compatibility database failed validation: {0}")]
    Invalid(String),
}

impl CompatDb {
    pub fn parse(text: &str) -> Result<CompatDb, CompatError> {
        if text.len() > MAX_DB_BYTES {
            return Err(CompatError::TooLarge);
        }
        let db: CompatDb = serde_json::from_str(text).map_err(|e| CompatError::Json(e.to_string()))?;
        if db.format_version != DB_FORMAT_VERSION {
            return Err(CompatError::Version(db.format_version));
        }
        db.validate()?;
        Ok(db)
    }

    pub fn load(path: &std::path::Path) -> Result<CompatDb, CompatError> {
        let meta = std::fs::metadata(path).map_err(|e| CompatError::Json(e.to_string()))?;
        if meta.len() as usize > MAX_DB_BYTES {
            return Err(CompatError::TooLarge);
        }
        let text = std::fs::read_to_string(path).map_err(|e| CompatError::Json(e.to_string()))?;
        CompatDb::parse(&text)
    }

    pub fn find(&self, id: &str) -> Option<&GameRecord> {
        self.games.iter().find(|g| g.id.eq_ignore_ascii_case(id))
    }

    /// Structural validation. This is a review aid for maintainers and CI; it cannot establish
    /// that a record is *correct*, only that it is well-formed and internally consistent.
    pub fn validate(&self) -> Result<(), CompatError> {
        let mut ids = BTreeSet::new();
        for game in &self.games {
            if game.id.trim().is_empty() || game.id.contains(char::is_whitespace) {
                return Err(CompatError::Invalid(format!(
                    "game id {:?} must be non-empty and contain no whitespace",
                    game.id
                )));
            }
            if !ids.insert(game.id.to_ascii_lowercase()) {
                return Err(CompatError::Invalid(format!("duplicate game id {:?}", game.id)));
            }
            if game.builds.is_empty() {
                return Err(CompatError::Invalid(format!("{:?} declares no builds", game.id)));
            }
            if game.classification.allows_game_specific() && game.config.is_none() {
                return Err(CompatError::Invalid(format!(
                    "{:?} claims {} without a configuration layout",
                    game.id,
                    game.classification.label()
                )));
            }
            if let Some(config) = &game.config {
                validate_relative_path(&config.relative_path)
                    .map_err(|e| CompatError::Invalid(format!("{:?}: {e}", game.id)))?;
                if game.settings.is_empty() {
                    return Err(CompatError::Invalid(format!(
                        "{:?} declares a configuration layout but no settings",
                        game.id
                    )));
                }
            }
            let mut setting_ids = BTreeSet::new();
            for s in &game.settings {
                if !setting_ids.insert(s.id.to_ascii_lowercase()) {
                    return Err(CompatError::Invalid(format!(
                        "{:?}: duplicate setting {:?}",
                        game.id, s.id
                    )));
                }
                if s.key.trim().is_empty() || s.key.contains(['\n', '\r', '=', '[']) {
                    return Err(CompatError::Invalid(format!(
                        "{:?}: setting {:?} has an unusable configuration key",
                        game.id, s.id
                    )));
                }
                validate_kind(&s.kind)
                    .map_err(|e| CompatError::Invalid(format!("{:?}/{:?}: {e}", game.id, s.id)))?;
            }
        }
        Ok(())
    }
}

fn validate_kind(kind: &crate::model::SettingKind) -> Result<(), String> {
    use crate::model::SettingKind;
    match kind {
        SettingKind::Quality { min, max } if min > max || *max > 4 => {
            Err("quality range must satisfy min <= max <= 4".into())
        }
        SettingKind::Integer { min, max } if min > max => Err("integer range must satisfy min <= max".into()),
        SettingKind::Choice { options } if options.is_empty() => Err("choice must list options".into()),
        SettingKind::Choice { options } => {
            for o in options {
                if o.trim().is_empty() || !o.chars().all(|c| c.is_ascii_graphic()) {
                    return Err(format!("choice option {o:?} must be non-empty ASCII"));
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Configuration paths are always relative to the game root and may not escape it.
pub fn validate_relative_path(p: &str) -> Result<(), String> {
    let p = p.trim();
    if p.is_empty() {
        return Err("path is empty".into());
    }
    if p.len() > 260 {
        return Err("path is longer than 260 characters".into());
    }
    if p.contains('\0') || p.contains('\\') && p.contains("..\\") {
        return Err("path contains a forbidden sequence".into());
    }
    if p.starts_with('/') || p.starts_with('\\') || p.contains(':') {
        return Err("path must be relative".into());
    }
    for part in p.split(['/', '\\']) {
        if part == ".." || part.is_empty() {
            return Err("path must not contain parent or empty segments".into());
        }
    }
    Ok(())
}

/// Convenience for the engine: the default value of a writable setting, if the domain has one.
pub fn default_value(spec: &SettingSpec) -> Option<SettingValue> {
    spec.kind.best()
}

/// A deterministic in-memory record used by unit tests and by the CLI's `self-check`. It is
/// never loaded from the bundled database, so no game can ever inherit test permissions.
#[cfg(test)]
pub(crate) fn test_record(classification: Classification, writable: bool, verified: bool) -> GameRecord {
    use crate::model::{SettingCategory, SettingKind, SettingSpec};
    GameRecord {
        id: "fixture".into(),
        title: "TaxPatcher Fixture".into(),
        store: "manual".into(),
        builds: vec!["1.0".into(), "1.*".into()],
        classification,
        anticheat: None,
        config: Some(ConfigLayout {
            relative_path: "settings/graphics.ini".into(),
            format: ConfigFormat::Ini,
            section: "Graphics".into(),
        }),
        settings: vec![
            SettingSpec {
                id: "shadows".into(),
                label: "Shadows".into(),
                category: SettingCategory::Shadows,
                key: "ShadowQuality".into(),
                kind: SettingKind::Quality { min: 0, max: 3 },
                gpu_cost: 4,
                cpu_cost: 1,
                writable,
            },
            SettingSpec {
                id: "textures".into(),
                label: "Textures".into(),
                category: SettingCategory::Textures,
                key: "TextureQuality".into(),
                kind: SettingKind::Quality { min: 0, max: 3 },
                gpu_cost: 3,
                cpu_cost: 1,
                writable,
            },
        ],
        evidence: vec![EvidenceRef {
            note: "unit-test fixture".into(),
            date: "2026-01-01".into(),
            verified,
        }],
        requirements: HardwareRequirements::default(),
        capture_allowed: false,
        overlay_allowed: false,
        benchmark_allowed: true,
        monitoring_allowed: true,
        notes: vec!["fixture record used by tests only".into()],
    }
}
