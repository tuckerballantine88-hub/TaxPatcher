//! Elevated operation broker: request model, validation and the two machine-scoped operations.
//!
//! The user-scoped interface never performs a privileged write itself. It writes a request
//! document, the user sees the exact privileged diff in the broker's own window, and the broker
//! re-validates the request digest and the current state immediately before acting, applies one
//! enumerated operation and exits. Every applied operation leaves a rollback record.
//!
//! Only two operations exist:
//!
//! * `power_scheme_set` — `PowerSetActiveScheme` (documented power API). Rollback: re-select the
//!   prior scheme GUID.
//! * `graphics_preference_set` — the documented per-application graphics preference value
//!   (`HKCU\Software\Microsoft\DirectX\UserGpuPreferences`). Rollback: restore the prior string,
//!   or delete the value if it did not exist.

use crate::model::now_unix;
use crate::vault::sha256_hex;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const REQUEST_FORMAT: &str = "taxpatcher.broker.request";
pub const REQUEST_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuPreference {
    /// Windows decides.
    Default,
    /// Power-saving adapter.
    PowerSaving,
    /// High-performance adapter.
    HighPerformance,
}

impl GpuPreference {
    pub fn registry_value(self) -> &'static str {
        match self {
            GpuPreference::Default => "GpuPreference=0;",
            GpuPreference::PowerSaving => "GpuPreference=1;",
            GpuPreference::HighPerformance => "GpuPreference=2;",
        }
    }

    pub fn parse(s: &str) -> Option<GpuPreference> {
        match s.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "default" | "letwindowsdecide" | "auto" => Some(GpuPreference::Default),
            "powersaving" | "power" | "integrated" => Some(GpuPreference::PowerSaving),
            "highperformance" | "high" | "performance" | "discrete" => {
                Some(GpuPreference::HighPerformance)
            }
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GpuPreference::Default => "Let Windows decide",
            GpuPreference::PowerSaving => "Power saving",
            GpuPreference::HighPerformance => "High performance",
        }
    }
}

/// The only operations the broker understands. Anything else is a parse failure, not a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum BrokerOp {
    PowerSchemeSet { scheme: String },
    GraphicsPreferenceSet { exe: String, preference: GpuPreference },
}

impl BrokerOp {
    pub fn label(&self) -> &'static str {
        match self {
            BrokerOp::PowerSchemeSet { .. } => "power_scheme_set",
            BrokerOp::GraphicsPreferenceSet { .. } => "graphics_preference_set",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestDoc {
    pub format: String,
    pub schema: u32,
    /// Digest of the approved optimization plan this request belongs to.
    pub plan_digest: String,
    /// State observed when the request was written. The broker refuses if it no longer matches.
    pub expected_before: Option<String>,
    pub issued_unix: u64,
    pub op: BrokerOp,
}

impl RequestDoc {
    pub fn new(op: BrokerOp, plan_digest: String, expected_before: Option<String>) -> RequestDoc {
        RequestDoc {
            format: REQUEST_FORMAT.to_string(),
            schema: REQUEST_SCHEMA,
            plan_digest,
            expected_before,
            issued_unix: now_unix(),
            op,
        }
    }

    pub fn digest(&self) -> String {
        sha256_hex(serde_json::to_string(self).unwrap_or_default().as_bytes())
    }
}

/// Acceptance bounds. Values outside them are refused before any privileged call is made.
pub fn validate(doc: &RequestDoc) -> Result<(), String> {
    if doc.format != REQUEST_FORMAT {
        return Err(format!("unexpected format '{}'", doc.format));
    }
    if doc.schema != REQUEST_SCHEMA {
        return Err(format!("unsupported request schema {}", doc.schema));
    }
    if doc.plan_digest.len() != 64 || !doc.plan_digest.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("plan digest must be 64 hexadecimal characters".into());
    }
    if let Some(before) = &doc.expected_before {
        if before.len() > 512 {
            return Err("expected_before is longer than 512 characters".into());
        }
    }
    match &doc.op {
        BrokerOp::PowerSchemeSet { scheme } => validate_guid(scheme),
        BrokerOp::GraphicsPreferenceSet { exe, preference: _ } => validate_exe_path(exe),
    }
}

pub fn validate_guid(text: &str) -> Result<(), String> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return Err("power scheme must be a GUID in 8-4-4-4-12 form".into());
    }
    for (index, b) in bytes.iter().enumerate() {
        let is_hyphen_position = matches!(index, 8 | 13 | 18 | 23);
        if is_hyphen_position {
            if *b != b'-' {
                return Err("power scheme GUID has a misplaced hyphen".into());
            }
        } else if !b.is_ascii_hexdigit() {
            return Err("power scheme GUID contains a non-hexadecimal character".into());
        }
    }
    Ok(())
}

pub fn validate_exe_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > 260 {
        return Err("executable path must be between 1 and 260 characters".into());
    }
    if path.contains("..") || path.contains('/') {
        return Err("executable path must be a simple absolute Windows path".into());
    }
    let bytes = path.as_bytes();
    if bytes.len() < 4 || bytes[1] != b':' || bytes[2] != b'\\' || !bytes[0].is_ascii_alphabetic() {
        return Err("executable path must start with a drive letter and a backslash".into());
    }
    if !path.to_ascii_lowercase().ends_with(".exe") {
        return Err("graphics preference applies to an .exe file".into());
    }
    Ok(())
}

/// Parses an 8-4-4-4-12 GUID into the mixed-endian 16-byte layout Windows uses.
pub fn guid_bytes(text: &str) -> Result<[u8; 16], String> {
    validate_guid(text)?;
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    let mut raw = [0u8; 16];
    for i in 0..16 {
        raw[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| "power scheme GUID is not hexadecimal".to_string())?;
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&[raw[3], raw[2], raw[1], raw[0]]);
    out[4..6].copy_from_slice(&[raw[5], raw[4]]);
    out[6..8].copy_from_slice(&[raw[7], raw[6]]);
    out[8..16].copy_from_slice(&raw[8..16]);
    Ok(out)
}

pub fn guid_string(bytes: &[u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[3], bytes[2], bytes[1], bytes[0], bytes[5], bytes[4], bytes[7], bytes[6],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

/// What was actually changed, kept for rollback and audit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrokerRecord {
    pub id: String,
    pub created_unix: u64,
    pub plan_digest: String,
    pub op: BrokerOp,
    pub before: Option<String>,
    pub after: String,
    pub rolled_back: bool,
}

impl BrokerRecord {
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{}.json", self.id)), text).map_err(|e| e.to_string())
    }

    pub fn list(dir: &Path) -> Vec<BrokerRecord> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(entry.path()) {
                    if let Ok(record) = serde_json::from_str::<BrokerRecord>(&text) {
                        out.push(record);
                    }
                }
            }
        }
        out.sort_by(|a, b| a.created_unix.cmp(&b.created_unix));
        out
    }
}

pub fn describe(op: &BrokerOp, before: Option<&str>) -> String {
    let before = before.unwrap_or("(not set)");
    match op {
        BrokerOp::PowerSchemeSet { scheme } => {
            format!("active power scheme: {before} -> {scheme}")
        }
        BrokerOp::GraphicsPreferenceSet { exe, preference } => format!(
            "graphics preference for {exe}: {before} -> {}",
            preference.registry_value()
        ),
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;

    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const REG_SZ: u32 = 1;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const ERROR_SUCCESS: i32 = 0;
    const GPU_PREFS_KEY: &str = "Software\\Microsoft\\DirectX\\UserGpuPreferences";

    #[link(name = "powrprof")]
    extern "system" {
        fn PowerGetActiveScheme(root: *mut c_void, guid: *mut *mut u8) -> u32;
        fn PowerSetActiveScheme(root: *mut c_void, guid: *const u8) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(handle: *mut c_void) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn RegSetKeyValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            kind: u32,
            data: *const c_void,
            size: u32,
        ) -> i32;
        fn RegDeleteKeyValueW(hkey: isize, subkey: *const u16, value: *const u16) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_active_scheme() -> Result<String, String> {
        let mut ptr: *mut u8 = ptr::null_mut();
        let status = unsafe { PowerGetActiveScheme(ptr::null_mut(), &mut ptr) };
        if status != 0 || ptr.is_null() {
            return Err(format!("PowerGetActiveScheme failed with code {status}"));
        }
        let mut bytes = [0u8; 16];
        unsafe {
            std::ptr::copy_nonoverlapping(ptr, bytes.as_mut_ptr(), 16);
            LocalFree(ptr as *mut c_void);
        }
        Ok(guid_string(&bytes))
    }

    pub fn set_active_scheme(scheme: &str) -> Result<(), String> {
        let bytes = guid_bytes(scheme)?;
        let status = unsafe { PowerSetActiveScheme(ptr::null_mut(), bytes.as_ptr()) };
        if status != 0 {
            return Err(format!("PowerSetActiveScheme failed with code {status}"));
        }
        Ok(())
    }

    pub fn read_gpu_preference(exe: &str) -> Result<Option<String>, String> {
        let subkey = wide(GPU_PREFS_KEY);
        let value = wide(exe);
        let mut buffer = [0u16; 256];
        let mut size = (buffer.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buffer.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return Ok(None);
        }
        let len = (size as usize / 2).saturating_sub(1).min(buffer.len());
        Ok(Some(String::from_utf16_lossy(&buffer[..len])))
    }

    pub fn write_gpu_preference(exe: &str, data: Option<&str>) -> Result<(), String> {
        let subkey = wide(GPU_PREFS_KEY);
        let value = wide(exe);
        let status = match data {
            Some(text) => {
                let wide_data = wide(text);
                unsafe {
                    RegSetKeyValueW(
                        HKEY_CURRENT_USER,
                        subkey.as_ptr(),
                        value.as_ptr(),
                        REG_SZ,
                        wide_data.as_ptr() as *const c_void,
                        (wide_data.len() * 2) as u32,
                    )
                }
            }
            None => unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, subkey.as_ptr(), value.as_ptr()) },
        };
        if status != ERROR_SUCCESS {
            return Err(format!("registry update failed with code {status}"));
        }
        Ok(())
    }

    pub fn apply(op: &BrokerOp, expected_before: Option<&str>) -> Result<(Option<String>, String), String> {
        match op {
            BrokerOp::PowerSchemeSet { scheme } => {
                let before = read_active_scheme()?;
                if let Some(expected) = expected_before {
                    if !before.eq_ignore_ascii_case(expected) {
                        return Err(format!(
                            "state changed since the request was written: expected {expected}, found {before}"
                        ));
                    }
                }
                if before.eq_ignore_ascii_case(scheme) {
                    return Err("the requested scheme is already active".into());
                }
                set_active_scheme(scheme)?;
                let after = read_active_scheme()?;
                if !after.eq_ignore_ascii_case(scheme) {
                    return Err(format!("verification failed: active scheme reads back as {after}"));
                }
                Ok((Some(before), after))
            }
            BrokerOp::GraphicsPreferenceSet { exe, preference } => {
                let before = read_gpu_preference(exe)?;
                if let Some(expected) = expected_before {
                    if before.as_deref() != Some(expected) {
                        return Err(format!(
                            "state changed since the request was written: expected {expected}, found {}",
                            before.as_deref().unwrap_or("(not set)")
                        ));
                    }
                }
                let after = preference.registry_value().to_string();
                write_gpu_preference(exe, Some(&after))?;
                if read_gpu_preference(exe)?.as_deref() != Some(after.as_str()) {
                    return Err("verification failed: graphics preference did not read back".into());
                }
                Ok((before, after))
            }
        }
    }

    pub fn rollback(record: &BrokerRecord) -> Result<(), String> {
        match &record.op {
            BrokerOp::PowerSchemeSet { .. } => {
                let prior = record
                    .before
                    .as_deref()
                    .ok_or_else(|| "rollback record has no prior scheme".to_string())?;
                set_active_scheme(prior)
            }
            BrokerOp::GraphicsPreferenceSet { exe, .. } => {
                write_gpu_preference(exe, record.before.as_deref())
            }
        }
    }
}

/// Reads the current state for an operation, so a request can record what it observed.
pub fn read_before(op: &BrokerOp) -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        match op {
            BrokerOp::PowerSchemeSet { .. } => win::read_active_scheme().map(Some),
            BrokerOp::GraphicsPreferenceSet { exe, .. } => win::read_gpu_preference(exe),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = op;
        Err("Windows-only operation".into())
    }
}

pub fn apply(op: &BrokerOp, expected_before: Option<&str>) -> Result<(Option<String>, String), String> {
    #[cfg(windows)]
    {
        win::apply(op, expected_before)
    }
    #[cfg(not(windows))]
    {
        let _ = (op, expected_before);
        Err("Windows-only operation".into())
    }
}

pub fn rollback(record: &BrokerRecord) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::rollback(record)
    }
    #[cfg(not(windows))]
    {
        let _ = record;
        Err("Windows-only operation".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(op: BrokerOp) -> RequestDoc {
        RequestDoc::new(op, "a".repeat(64), None)
    }

    #[test]
    fn guids_round_trip_through_the_windows_layout() {
        let text = "381b4222-f694-41f0-9685-ff5bb260df2e";
        let bytes = guid_bytes(text).unwrap();
        assert_eq!(guid_string(&bytes), text);
        assert_eq!(&bytes[0..4], &[0x22, 0x42, 0x1b, 0x38]);
    }

    #[test]
    fn malformed_requests_are_refused() {
        assert!(validate(&request(BrokerOp::PowerSchemeSet {
            scheme: "not-a-guid".into()
        }))
        .is_err());
        assert!(validate(&request(BrokerOp::GraphicsPreferenceSet {
            exe: "relative\\game.exe".into(),
            preference: GpuPreference::HighPerformance
        }))
        .is_err());
        assert!(validate(&request(BrokerOp::GraphicsPreferenceSet {
            exe: "C:\\Games\\..\\game.exe".into(),
            preference: GpuPreference::HighPerformance
        }))
        .is_err());
        assert!(validate(&request(BrokerOp::GraphicsPreferenceSet {
            exe: "C:\\Games\\game.exe".into(),
            preference: GpuPreference::HighPerformance
        }))
        .is_ok());
    }

    #[test]
    fn digest_binds_the_whole_request() {
        let mut doc = request(BrokerOp::PowerSchemeSet {
            scheme: "381b4222-f694-41f0-9685-ff5bb260df2e".into(),
        });
        let digest = doc.digest();
        assert_eq!(digest.len(), 64);
        doc.plan_digest = "b".repeat(64);
        assert_ne!(digest, doc.digest());
    }

    #[test]
    fn preference_labels_match_the_documented_registry_values() {
        assert_eq!(GpuPreference::HighPerformance.registry_value(), "GpuPreference=2;");
        assert_eq!(GpuPreference::parse("high"), Some(GpuPreference::HighPerformance));
        assert_eq!(GpuPreference::parse("power-saving"), Some(GpuPreference::PowerSaving));
        assert_eq!(GpuPreference::parse("nonsense"), None);
    }
}
