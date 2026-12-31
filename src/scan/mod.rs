//! TaxScan: hardware detection.
//!
//! Detection reports what the platform exposes and nothing else. Every group of facts carries a
//! provenance string naming the interface that produced it, and a missing interface produces a
//! warning plus an unknown value — never a default that looks like a measurement.
//!
//! The Windows provider lives in [`windows`]. A profile can also be loaded from JSON, which is
//! how tests and the reference harness exercise the engine without physical hardware.

use crate::model::{HardwareProfile, now_unix};
use serde::Deserialize;

#[cfg(windows)]
mod dxgi;
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detection {
    pub hardware: HardwareProfile,
    /// Interfaces that produced the profile, in the order they ran.
    pub methods: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("hardware profile is not valid: {0}")]
    Json(String),
}

/// Captures the current machine's profile. On a platform without a provider this returns an
/// explicitly-unknown profile rather than a plausible invention.
pub fn detect() -> Detection {
    #[cfg(windows)]
    {
        windows::detect()
    }
    #[cfg(not(windows))]
    {
        Detection {
            hardware: unknown_profile(),
            methods: vec!["no detection provider for this platform".into()],
            warnings: vec!["hardware detection requires Windows".into()],
        }
    }
}

#[allow(dead_code)]
fn unknown_profile() -> HardwareProfile {
    HardwareProfile::unknown()
}

/// Reads a profile description from JSON. Used by `taxpatch scan --fixture <file>`, by tests and
/// by the UI's "simulated profile" preview mode, which labels the result as simulated.
pub fn from_json(text: &str) -> Result<HardwareProfile, ScanError> {
    let mut profile: HardwareProfile =
        serde_json::from_str(text).map_err(|e| ScanError::Json(e.to_string()))?;
    if profile.captured_at_unix == 0 {
        profile.captured_at_unix = now_unix();
    }
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_profile_is_explicit() {
        let d = Detection {
            hardware: unknown_profile(),
            methods: vec![],
            warnings: vec![],
        };
        assert_eq!(d.hardware.arch, crate::model::Arch::Unknown);
        assert_eq!(d.hardware.system_ram_mb, 0);
        assert!(d.hardware.provenance.iter().any(|p| p.contains("unknown") || p.contains("no supported")));
    }

    #[test]
    fn json_round_trip() {
        let p = unknown_profile();
        let text = serde_json::to_string(&p).unwrap();
        let back = from_json(&text).unwrap();
        assert_eq!(back.arch, p.arch);
        assert!(back.captured_at_unix > 0);
    }

    #[test]
    fn malformed_profile_is_rejected() {
        assert!(from_json("{ not json }").is_err());
        assert!(from_json(r#"{"surprise": true}"#).is_err());
    }
}
