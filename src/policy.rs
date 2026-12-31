//! TaxShield: mandatory, deny-by-default operation policy.
//!
//! There is deliberately no "advanced mode" switch, no imported profile and no configuration
//! key that relaxes any rule in this file. Every mutating path in the application — game
//! settings, Windows preferences, capture, overlay, benchmarking and package import — calls
//! [`review`] before it acts, and refuses on any error. When this module cannot positively
//! establish that an operation is permitted, it denies.

use crate::compat::GameRecord;
use crate::model::SettingValue;
use serde::{Deserialize, Serialize};

pub const POLICY_VERSION: &str = "1";

/// The only mechanisms an adapter may use. An identifier outside this list is rejected, so a
/// package or profile cannot introduce a new technique by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Edit a documented, user-editable game configuration file.
    GameConfiguration,
    /// Change a documented Windows preference through a supported API.
    WindowsPreference,
    /// Present a documented driver preference as an instruction, without writing it.
    DriverGuidance,
    /// Capture a user-selected window through documented OS capture APIs (no injection).
    Capture,
    /// Draw a non-injected, click-through overlay.
    Overlay,
    /// Collect presentation timing through a permitted monitoring interface.
    Benchmark,
}

impl Method {
    pub fn from_id(id: &str) -> Option<Method> {
        match id.trim().to_ascii_lowercase().as_str() {
            "game_configuration" | "game_config" => Some(Method::GameConfiguration),
            "windows_preference" | "windows" => Some(Method::WindowsPreference),
            "driver_guidance" | "driver_advice" => Some(Method::DriverGuidance),
            "capture" => Some(Method::Capture),
            "overlay" => Some(Method::Overlay),
            "benchmark" | "monitoring" => Some(Method::Benchmark),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Method::GameConfiguration => "game_configuration",
            Method::WindowsPreference => "windows_preference",
            Method::DriverGuidance => "driver_guidance",
            Method::Capture => "capture",
            Method::Overlay => "overlay",
            Method::Benchmark => "benchmark",
        }
    }
}

/// Techniques that are prohibited without exception. Listed here so the interface can explain
/// the boundary, and checked when an operation names its mechanism.
pub const PROHIBITED_MECHANISMS: &[&str] = &[
    "process injection",
    "code injection",
    "memory manipulation",
    "unauthorised process hooking",
    "executable modification",
    "binary patching of game files",
    "protected asset modification",
    "shader replacement",
    "anti-cheat bypass or disable",
    "security software changes",
    "DRM circumvention",
    "hardware identity spoofing",
    "driver signature bypass",
    "kernel-level manipulation",
    "undocumented registry writes",
    "overclocking or voltage changes",
    "firmware modification",
    "execution of imported content",
    "concealment from security systems",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsArea {
    PowerPlan,
    GraphicsPreference,
    GpuPreference,
    GameMode,
}

/// Privileged Windows areas are applied by the elevated broker, not by the user-scoped process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elevation {
    None,
    /// User-scoped preference: safe for the invoking user, no elevation.
    User,
    /// Machine-scoped: requires the approved operation broker.
    Machine,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Denial {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for Denial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for Denial {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permission {
    pub method: Method,
    pub elevation: Elevation,
    /// Statement of what the operation does, shown verbatim in the approval summary.
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation<'a> {
    WriteGameSetting { setting_id: &'a str, value: &'a SettingValue },
    WriteWindowsSetting { area: WindowsArea },
    StartCapture,
    ShowOverlay,
    StartBenchmark,
    RestoreFromJournal,
}

impl Operation<'_> {
    fn mutates(self) -> bool {
        !matches!(self, Operation::StartBenchmark)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub record: &'a GameRecord,
    pub build: &'a str,
    pub operation: Operation<'a>,
    /// True only when the user has seen this exact operation and approved it. Approval is
    /// bound by the caller to the plan digest; it is not a global "trust this app" flag.
    pub approved: bool,
}

fn deny(code: &'static str, message: impl Into<String>) -> Denial {
    Denial { code, message: message.into() }
}

/// The single entry point. Any caller that writes must obtain an `Permission` here first.
pub fn review(req: Request<'_>) -> Result<Permission, Denial> {
    if req.operation.mutates() && !req.approved {
        return Err(deny(
            "approval_required",
            "no change is applied without explicit approval of the exact proposed operation",
        ));
    }

    let caps = req.record.capabilities(req.build);

    match req.operation {
        Operation::WriteGameSetting { setting_id, value } => {
            if !caps.can_apply_game_settings {
                let why = if caps.reasons.is_empty() {
                    format!("capability set is {}", caps.classification.label())
                } else {
                    caps.reasons.join("; ")
                };
                return Err(deny(
                    "policy_withheld",
                    format!("game-specific changes are withheld for this build: {why}"),
                ));
            }
            let Some(spec) = req.record.setting(setting_id) else {
                return Err(deny(
                    "unknown_setting",
                    format!("'{setting_id}' is not a declared setting of this record"),
                ));
            };
            if !spec.writable {
                return Err(deny(
                    "not_writable",
                    format!("'{}' is advisory only and is never written", spec.id),
                ));
            }
            if !spec.kind.accepts(value) {
                return Err(deny(
                    "value_out_of_domain",
                    format!(
                        "{} is not a permitted value for '{}'",
                        value.label(),
                        spec.id
                    ),
                ));
            }
            Ok(Permission {
                method: Method::GameConfiguration,
                elevation: Elevation::User,
                description: format!(
                    "write '{}' = {} to {}",
                    spec.key,
                    value.config_text(),
                    req.record
                        .config
                        .as_ref()
                        .map(|c| c.relative_path.as_str())
                        .unwrap_or("<no layout>")
                ),
            })
        }
        Operation::WriteWindowsSetting { area } => {
            let (elevation, description) = match area {
                WindowsArea::PowerPlan => (
                    Elevation::Machine,
                    "switch the active Windows power scheme through the supported power API".to_string(),
                ),
                WindowsArea::GraphicsPreference => (
                    Elevation::Machine,
                    "set the per-application graphics preference for this game".to_string(),
                ),
                WindowsArea::GpuPreference => (
                    Elevation::Machine,
                    "select the preferred graphics adapter for this game".to_string(),
                ),
                WindowsArea::GameMode => (
                    Elevation::User,
                    "read or set the documented Game Mode preference".to_string(),
                ),
            };
            Ok(Permission { method: Method::WindowsPreference, elevation, description })
        }
        Operation::StartCapture => {
            if !caps.can_capture {
                return Err(deny(
                    "capture_not_permitted",
                    "external capture is not permitted for this game or build",
                ));
            }
            Ok(Permission {
                method: Method::Capture,
                elevation: Elevation::None,
                description: "capture the selected game window through documented OS capture APIs".into(),
            })
        }
        Operation::ShowOverlay => {
            if !caps.can_overlay {
                return Err(deny(
                    "overlay_not_permitted",
                    "the performance overlay is not permitted for this game or build",
                ));
            }
            Ok(Permission {
                method: Method::Overlay,
                elevation: Elevation::None,
                description: "draw a non-injected, click-through overlay showing FPS and temperatures".into(),
            })
        }
        Operation::StartBenchmark => {
            if !caps.can_benchmark || !caps.can_monitor {
                return Err(deny(
                    "benchmark_not_permitted",
                    "permitted performance measurement is not available for this game or build",
                ));
            }
            Ok(Permission {
                method: Method::Benchmark,
                elevation: Elevation::None,
                description: "record presentation timings through a permitted monitoring interface".into(),
            })
        }
        Operation::RestoreFromJournal => Ok(Permission {
            method: Method::GameConfiguration,
            elevation: Elevation::User,
            description: "restore a recorded pre-state from the transaction journal".into(),
        }),
    }
}

/// Adapters declare a mechanism; anything that is not on the allow-list is refused.
pub fn require_method(id: &str) -> Result<Method, Denial> {
    Method::from_id(id).ok_or_else(|| {
        deny(
            "mechanism_not_permitted",
            format!("'{id}' is not a permitted mechanism; unknown mechanisms are refused"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::{Classification, ConfigFormat, ConfigLayout, EvidenceRef, HardwareRequirements};
    use crate::model::{SettingCategory, SettingKind};

    fn record(writable: bool) -> GameRecord {
        GameRecord {
            id: "fixture".into(),
            title: "Fixture".into(),
            store: "manual".into(),
            builds: vec!["1.0".into()],
            classification: Classification::Full,
            anticheat: None,
            config: Some(ConfigLayout {
                relative_path: "settings/graphics.ini".into(),
                format: ConfigFormat::Ini,
                section: "Graphics".into(),
            }),
            settings: vec![crate::model::SettingSpec {
                id: "shadows".into(),
                label: "Shadows".into(),
                category: SettingCategory::Shadows,
                key: "ShadowQuality".into(),
                kind: SettingKind::Quality { min: 0, max: 3 },
                gpu_cost: 4,
                cpu_cost: 1,
                writable,
            }],
            evidence: vec![EvidenceRef { note: "fixture".into(), date: "2026-01-01".into(), verified: true }],
            requirements: HardwareRequirements::default(),
            capture_allowed: true,
            overlay_allowed: false,
            benchmark_allowed: true,
            monitoring_allowed: true,
            notes: vec![],
        }
    }

    #[test]
    fn unapproved_mutation_is_denied() {
        let r = record(true);
        let v = SettingValue::Quality(1);
        let err = review(Request {
            record: &r,
            build: "1.0",
            operation: Operation::WriteGameSetting { setting_id: "shadows", value: &v },
            approved: false,
        })
        .unwrap_err();
        assert_eq!(err.code, "approval_required");
    }

    #[test]
    fn unverified_build_withdraws_game_specific_changes() {
        let r = record(true);
        let v = SettingValue::Quality(1);
        let err = review(Request {
            record: &r,
            build: "1.1",
            operation: Operation::WriteGameSetting { setting_id: "shadows", value: &v },
            approved: true,
        })
        .unwrap_err();
        assert_eq!(err.code, "policy_withheld");
    }

    #[test]
    fn value_outside_domain_is_denied() {
        let r = record(true);
        let v = SettingValue::Quality(9);
        let err = review(Request {
            record: &r,
            build: "1.0",
            operation: Operation::WriteGameSetting { setting_id: "shadows", value: &v },
            approved: true,
        })
        .unwrap_err();
        assert_eq!(err.code, "value_out_of_domain");
    }

    #[test]
    fn overlay_permission_is_independent_of_settings_permission() {
        let r = record(true);
        let err = review(Request {
            record: &r,
            build: "1.0",
            operation: Operation::ShowOverlay,
            approved: true,
        })
        .unwrap_err();
        assert_eq!(err.code, "overlay_not_permitted");
    }
}
