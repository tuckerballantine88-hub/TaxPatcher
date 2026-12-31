//! TaxCore / TaxPort / TaxEngine: bottleneck reasoning and optimization plan generation.
//!
//! The engine is deterministic and rule-based. It reasons from declared capabilities, declared
//! requirements and declared setting domains — never from invented measurements. Every proposal
//! it makes is a *proposal*: it carries a reason, and TaxShield still has to permit it and the
//! user still has to approve it.

use crate::compat::GameRecord;
use crate::model::{
    Assessment, Bottleneck, HardwareProfile, OptimizationPlan, PowerSource, Preset, ProposedChange,
    SettingCategory, SettingKind, SettingSpec, SettingValue,
};
use crate::vault::sha256_hex;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("game-specific optimization is withheld for this build: {0}")]
    Withheld(String),
    #[error("this record declares no writable setting")]
    NoWritableSettings,
    #[error("no configuration layout is declared")]
    NoLayout,
    #[error("target frame rate must be between 1 and 1000")]
    BadTarget,
}

/// Deterministic assessment of what limits this computer for this game. `confidence` is an
/// expression of how much rests on declared requirements versus inference, and the UI presents
/// it as such — it is not a score derived from testing.
pub fn assess(hardware: &HardwareProfile, record: &GameRecord) -> crate::model::Assessment {
    let mut reasons = Vec::new();
    let mut blockers = Vec::new();

    for feature in &record.requirements.required_features {
        let f = feature.to_ascii_lowercase();
        if !hardware.cpu_features.iter().any(|h| h.eq_ignore_ascii_case(&f)) {
            blockers.push(format!(
                "the processor does not report the required '{f}' capability"
            ));
        }
    }
    if let Some(min_vram) = record.requirements.min_dedicated_vram_mb {
        if hardware.total_vram_mb() < min_vram {
            blockers.push(format!(
                "the graphics adapter has {} MB of dedicated memory; this game declares {min_vram} MB",
                hardware.total_vram_mb()
            ));
        }
    }
    if let Some(min_ram) = record.requirements.min_system_ram_mb {
        if hardware.system_ram_mb > 0 && hardware.system_ram_mb < min_ram {
            blockers.push(format!(
                "system memory is {} MB; this game declares {min_ram} MB",
                hardware.system_ram_mb
            ));
        }
    }
    if let Some(min_level) = &record.requirements.min_feature_level {
        let gpu_level = hardware
            .primary_gpu()
            .and_then(|g| g.feature_level.as_deref())
            .map(|s| s.to_ascii_lowercase());
        match gpu_level {
            Some(level) if feature_level_rank(&level) < feature_level_rank(&min_level.to_ascii_lowercase()) => {
                blockers.push(format!(
                    "the graphics adapter reports feature level {level}; this game declares {min_level}"
                ));
            }
            None => reasons.push(
                "the Direct3D feature level could not be established, so a declared minimum cannot be confirmed"
                    .to_string(),
            ),
            _ => {}
        }
    }

    if !blockers.is_empty() {
        return crate::model::Assessment {
            primary: Bottleneck::Unsupported,
            confidence: 0.9,
            reasons,
            hard_blockers: blockers,
        };
    }

    let vram = hardware.total_vram_mb();
    let cores = hardware.logical_cores;
    let ram = hardware.system_ram_mb;

    // Ordered heuristics: the most concrete observation wins, and everything below it is
    // reported as a secondary reason so the user can see why the conclusion was drawn.
    let (primary, confidence) = if vram > 0 && vram <= 2048 {
        reasons.push(format!(
            "{vram} MB of dedicated graphics memory is below what current demanding titles typically require"
        ));
        (Bottleneck::Vram, 0.6)
    } else if ram > 0 && ram < 8192 {
        reasons.push(format!("{ram} MB of system memory leaves little headroom for a modern game"));
        (Bottleneck::SystemMemory, 0.45)
    } else if cores > 0 && cores <= 4 {
        reasons.push(format!(
            "{cores} logical processors are likely to limit simulation-heavy titles"
        ));
        (Bottleneck::Cpu, 0.45)
    } else if hardware.primary_gpu().is_some_and(|g| g.integrated && g.dedicated_vram_mb <= 1024) {
        reasons.push("the active adapter is integrated graphics sharing system memory".to_string());
        (Bottleneck::Gpu, 0.6)
    } else if hardware.primary_gpu().is_some() {
        reasons.push("no declared requirement is unmet; graphics work is assumed to dominate".to_string());
        (Bottleneck::Gpu, 0.35)
    } else {
        reasons.push("no graphics adapter could be identified".to_string());
        (Bottleneck::Unknown, 0.1)
    };

    if hardware.power_source == PowerSource::Battery && hardware.device_class.is_portable() {
        reasons.push(
            "running on battery: the power budget, not only the hardware, will limit sustained performance"
                .to_string(),
        );
    }
    if hardware.os_version.is_empty() || hardware.os_version == "unknown" {
        reasons.push("the operating-system version could not be established".to_string());
    }

    crate::model::Assessment {
        primary,
        confidence,
        reasons,
        hard_blockers: Vec::new(),
    }
}

fn feature_level_rank(level: &str) -> u8 {
    match level.trim() {
        "9_1" => 1,
        "9_2" => 2,
        "9_3" => 3,
        "10_0" => 4,
        "10_1" => 5,
        "11_0" => 6,
        "11_1" => 7,
        "12_0" => 8,
        "12_1" => 9,
        "12_2" => 10,
        _ => 0,
    }
}

pub struct PlanInput<'a> {
    pub record: &'a GameRecord,
    pub build: &'a str,
    pub hardware: &'a HardwareProfile,
    pub preset: Preset,
    pub target_fps: u32,
}

/// Stable identity of the hardware that a plan was made for, so a later hardware change can be
/// detected and re-assessment recommended (never applied automatically).
pub fn hardware_fingerprint(hardware: &HardwareProfile) -> String {
    let mut parts: Vec<String> = vec![
        hardware.arch_label().to_string(),
        format!("ram{}", hardware.system_ram_mb),
        format!("cpu{}x{}", hardware.physical_cores, hardware.logical_cores),
        hardware.os_build.clone(),
    ];
    let mut gpus: Vec<String> = hardware
        .gpus
        .iter()
        .map(|g| {
            format!(
                "{}|{}|{}",
                g.name.to_ascii_lowercase(),
                g.dedicated_vram_mb,
                if g.integrated { "i" } else { "d" }
            )
        })
        .collect();
    gpus.sort();
    parts.extend(gpus);
    sha256_hex(parts.join(";").as_bytes())
}

impl HardwareProfile {
    fn arch_label(&self) -> &'static str {
        use crate::model::Arch;
        match self.arch {
            Arch::X86 => "x86",
            Arch::X86_64 => "x64",
            Arch::Aarch64 => "arm64",
            Arch::Unknown => "unknown",
        }
    }
}

/// How far to lower an ordered quality ladder for this preset and this bottleneck.
fn reduction_steps(preset: Preset, spec: &SettingSpec, primary: Bottleneck) -> u8 {
    let severity = preset.severity();
    if severity == 0 {
        return 0; // Advanced: the user drives the controls.
    }
    // Reducing a CPU-sensitive setting does nothing for a GPU-bound machine, and vice versa.
    let relevant = match primary {
        Bottleneck::Gpu | Bottleneck::Vram => spec.gpu_cost > 0 || spec.cpu_cost == 0,
        Bottleneck::Cpu => spec.cpu_cost > 0 || spec.gpu_cost == 0,
        _ => true,
    };
    if !relevant {
        return 0;
    }
    let heavy = spec.gpu_cost >= 5 || spec.cpu_cost >= 5;
    match severity {
        1 => {
            if heavy && matches!(primary, Bottleneck::Gpu | Bottleneck::Vram) {
                1
            } else {
                0
            }
        }
        2 => {
            if heavy {
                2
            } else {
                1
            }
        }
        3 => {
            if heavy {
                3
            } else {
                2
            }
        }
        _ => 4,
    }
}

/// Generates a plan. Nothing is applied; the caller presents the plan, and applying it requires
/// an explicit approval bound to [`plan_digest`].
pub fn build_plan(input: PlanInput<'_>) -> Result<OptimizationPlan, EngineError> {
    if input.target_fps == 0 || input.target_fps > 1000 {
        return Err(EngineError::BadTarget);
    }
    if input.record.config.is_none() {
        return Err(EngineError::NoLayout);
    }
    let caps = input.record.capabilities(input.build);
    if !caps.can_apply_game_settings {
        return Err(EngineError::Withheld(caps.reasons.join("; ")));
    }
    let writable: Vec<&SettingSpec> = input.record.settings.iter().filter(|s| s.writable).collect();
    if writable.is_empty() {
        return Err(EngineError::NoWritableSettings);
    }

    let assessment = assess(input.hardware, input.record);
    let mut changes = Vec::new();
    let mut notes = Vec::new();

    for spec in writable {
        if let Some(value) = proposed_value(spec, &input, &assessment, &mut notes) {
            changes.push(ProposedChange {
                setting_id: spec.id.clone(),
                label: spec.label.clone(),
                category: spec.category,
                before: None, // filled from the file when the plan is applied
                after: value,
                reason: reason_for(spec, &assessment, input.preset),
            });
        }
    }

    if assessment.primary == Bottleneck::Unsupported || !assessment.hard_blockers.is_empty() {
        notes.push(
            "a declared hardware requirement is not met; configuration changes cannot substitute for it"
                .to_string(),
        );
    }
    if !input.hardware.has_sensor(crate::model::SensorCapability::GpuTemperature) {
        notes.push(
            "this device exposes no supported GPU temperature interface; thermal readings will be reported as unavailable"
                .to_string(),
        );
    }
    if input.preset == Preset::Automatic {
        notes.push(
            "no measured history exists yet for this configuration, so Automatic behaved like Balanced; benchmarking will refine it"
                .to_string(),
        );
    }

    Ok(OptimizationPlan {
        game_id: input.record.id.clone(),
        game_title: input.record.title.clone(),
        build: input.build.to_string(),
        preset: input.preset,
        target_fps: input.target_fps,
        hardware_fingerprint: hardware_fingerprint(input.hardware),
        assessment,
        changes,
        notes,
    })
}

fn proposed_value(
    spec: &SettingSpec,
    input: &PlanInput<'_>,
    assessment: &crate::model::Assessment,
    notes: &mut Vec<String>,
) -> Option<SettingValue> {
    use SettingCategory as C;

    match &spec.kind {
        SettingKind::Quality { min, max } => {
            // Quality ladders are the main lever; frame-rate enablers are handled below.
            if matches!(spec.category, C::Upscaling | C::FrameGeneration) {
                return None;
            }
            let steps = reduction_steps(input.preset, spec, assessment.primary);
            if steps == 0 {
                return None;
            }
            let level = (*max).saturating_sub(steps).max(*min);
            Some(SettingValue::Quality(level))
        }
        SettingKind::Integer { min, max } => {
            if spec.category == C::FrameRateLimit {
                let target = input.target_fps as i64;
                if target >= *min && target <= *max {
                    return Some(SettingValue::Integer(target));
                }
                notes.push(format!(
                    "the frame-rate limit of '{}' cannot express {} FPS",
                    spec.id, input.target_fps
                ));
            }
            None
        }
        SettingKind::Boolean => {
            let reduce = !matches!(input.preset, Preset::Advanced)
                && (input.preset.severity() >= 2 || assessment.primary == Bottleneck::Gpu);
            match spec.category {
                C::MotionBlur | C::DepthOfField => {
                    if reduce {
                        Some(SettingValue::Boolean(false))
                    } else {
                        None
                    }
                }
                C::Upscaling | C::FrameGeneration => {
                    if assessment.primary == Bottleneck::Gpu && input.preset.severity() >= 1 {
                        Some(SettingValue::Boolean(true))
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
        SettingKind::Choice { options } => {
            if matches!(spec.category, C::Upscaling | C::FrameGeneration) {
                if assessment.primary != Bottleneck::Gpu && assessment.primary != Bottleneck::Vram {
                    return None;
                }
                let wanted: &[&str] = match input.preset.severity() {
                    0 | 1 => &["quality", "balanced", "fsr"],
                    2 => &["balanced", "performance", "fsr"],
                    _ => &["performance", "ultra performance", "fsr"],
                };
                for w in wanted {
                    if let Some(opt) = options.iter().find(|o| o.to_ascii_lowercase().contains(w)) {
                        return Some(SettingValue::Choice(opt.clone()));
                    }
                }
                None
            } else {
                None
            }
        }
    }
}

fn reason_for(spec: &SettingSpec, assessment: &Assessment, preset: Preset) -> String {
    let basis = match assessment.primary {
        Bottleneck::Gpu => "graphics processing is the leading limit",
        Bottleneck::Vram => "dedicated graphics memory is the leading limit",
        Bottleneck::Cpu => "processor work is the leading limit",
        Bottleneck::SystemMemory => "system memory is the leading limit",
        Bottleneck::Unknown => "no limit could be identified from declared capabilities",
        Bottleneck::Unsupported => "a declared hardware requirement is unmet",
        Bottleneck::Storage => "storage is the leading limit",
        Bottleneck::Thermal => "thermal limits are the leading limit",
        Bottleneck::Power => "the power budget is the leading limit",
    };
    format!(
        "'{}' is adjusted for the {} preset because {basis} (declared GPU weight {}, CPU weight {})",
        spec.label,
        preset.label(),
        spec.gpu_cost,
        spec.cpu_cost
    )
}

/// SHA-256 over the canonical plan JSON: the approval the user gives is bound to this digest.
pub fn plan_digest(plan: &OptimizationPlan) -> String {
    let canonical = serde_json::to_string(plan).unwrap_or_default();
    sha256_hex(canonical.as_bytes())
}

/// TaxBalance without measurement: the cheap visual wins a Thorough run may offer *after* a
/// target is met. It never applies anything, and it never proposes raising a setting whose
/// declared cost exceeds the headroom it was asked about.
pub fn quality_recovery(
    plan: &OptimizationPlan,
    record: &GameRecord,
    max_gpu_cost: u8,
) -> Vec<ProposedChange> {
    let mut out = Vec::new();
    for change in &plan.changes {
        let Some(spec) = record.setting(&change.setting_id) else { continue };
        if spec.gpu_cost > max_gpu_cost {
            continue;
        }
        let SettingValue::Quality(level) = &change.after else { continue };
        let SettingKind::Quality { max, .. } = &spec.kind else { continue };
        if *level >= *max {
            continue;
        }
        out.push(ProposedChange {
            setting_id: spec.id.clone(),
            label: spec.label.clone(),
            category: spec.category,
            before: Some(SettingValue::Quality(*level)),
            after: SettingValue::Quality(*level + 1),
            reason: format!(
                "restore one level of '{}' (declared GPU weight {}) only if the next measurement still meets {} FPS",
                spec.label, spec.gpu_cost, plan.target_fps
            ),
        });
    }
    out.sort_by_key(|c| c.category.label());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::test_record;
    use crate::compat::Classification;
    use crate::model::{Arch, GpuInfo, GpuVendor, DeviceClass};

    fn gpu(name: &str, vram: u64, integrated: bool) -> GpuInfo {
        GpuInfo {
            name: name.into(),
            vendor: GpuVendor::Intel,
            dedicated_vram_mb: vram,
            integrated,
            driver_version: None,
            feature_level: Some("12_1".into()),
        }
    }

    fn hardware(vram: u64, ram: u64, cores: u16, features: Vec<&str>) -> HardwareProfile {
        HardwareProfile {
            captured_at_unix: 0,
            os_name: "Windows 11".into(),
            os_version: "10.0.26100".into(),
            os_build: "26100".into(),
            arch: Arch::X86_64,
            cpu_name: "Test CPU".into(),
            physical_cores: cores / 2,
            logical_cores: cores,
            cpu_features: features.into_iter().map(|s| s.to_string()).collect(),
            gpus: vec![gpu("Test GPU", vram, false)],
            system_ram_mb: ram,
            display: None,
            device_class: DeviceClass::BudgetLaptop,
            power_source: PowerSource::Ac,
            battery_percent: None,
            sensors: vec![],
            provenance: vec!["test".into()],
        }
    }

    #[test]
    fn plan_is_generated_for_a_verified_record() {
        let record = test_record(Classification::Full, true, true);
        let hw = hardware(8192, 16384, 8, vec!["avx2"]);
        let plan = build_plan(PlanInput {
            record: &record,
            build: "1.0",
            hardware: &hw,
            preset: Preset::LowSpec,
            target_fps: 60,
        })
        .unwrap();
        assert!(!plan.is_empty());
        assert!(plan.changes.iter().all(|c| c.before.is_none()));
        assert!(plan.changes.iter().any(|c| c.setting_id == "shadows"));
    }

    #[test]
    fn unverified_build_produces_no_plan() {
        let record = test_record(Classification::Full, true, true);
        let hw = hardware(8192, 16384, 8, vec!["avx2"]);
        let err = build_plan(PlanInput {
            record: &record,
            build: "9.9",
            hardware: &hw,
            preset: Preset::Balanced,
            target_fps: 60,
        })
        .unwrap_err();
        assert!(matches!(err, EngineError::Withheld(_)));
    }

    #[test]
    fn unmet_requirement_is_reported_not_worked_around() {
        let mut record = test_record(Classification::Full, true, true);
        record.requirements.required_features = vec!["avx2".into()];
        record.requirements.min_dedicated_vram_mb = Some(8192);
        let hw = hardware(2048, 8192, 4, vec!["sse2"]);
        let assessment = assess(&hw, &record);
        assert_eq!(assessment.primary, Bottleneck::Unsupported);
        assert_eq!(assessment.hard_blockers.len(), 2);
    }

    #[test]
    fn advanced_preset_changes_nothing_automatically() {
        let record = test_record(Classification::Full, true, true);
        let hw = hardware(4096, 8192, 8, vec![]);
        let plan = build_plan(PlanInput {
            record: &record,
            build: "1.0",
            hardware: &hw,
            preset: Preset::Advanced,
            target_fps: 60,
        })
        .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn cpu_bottleneck_does_not_lower_pure_gpu_settings() {
        let mut record = test_record(Classification::Full, true, true);
        record.settings[0].gpu_cost = 8;
        record.settings[0].cpu_cost = 0;
        record.settings[1].gpu_cost = 0;
        record.settings[1].cpu_cost = 8;
        let hw = hardware(8192, 8192, 4, vec![]);
        let plan = build_plan(PlanInput {
            record: &record,
            build: "1.0",
            hardware: &hw,
            preset: Preset::Potato,
            target_fps: 30,
        })
        .unwrap();
        assert!(plan.changes.iter().all(|c| c.setting_id == "textures"));
    }

    #[test]
    fn plan_digest_is_stable() {
        let record = test_record(Classification::Full, true, true);
        let hw = hardware(8192, 16384, 8, vec![]);
        let make = || {
            build_plan(PlanInput {
                record: &record,
                build: "1.0",
                hardware: &hw,
                preset: Preset::Balanced,
                target_fps: 60,
            })
            .unwrap()
        };
        assert_eq!(plan_digest(&make()), plan_digest(&make()));
    }
}
