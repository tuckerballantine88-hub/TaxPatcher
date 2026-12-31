//! Shared data model: hardware, settings, plans, presets and compatibility vocabulary.
//!
//! All persisted structures are versioned and strictly parsed (`deny_unknown_fields`); they are
//! treated as untrusted input everywhere, including files this application wrote itself.

use serde::{Deserialize, Serialize};

/// Wall-clock instant, in whole seconds since the Unix epoch. Stored instead of a formatted
/// string so records stay comparable across locales and time zones.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arch {
    X86,
    X86_64,
    Aarch64,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Qualcomm,
    Microsoft,
    Other,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceClass {
    LowEndDesktop,
    GamingDesktop,
    BudgetLaptop,
    GamingLaptop,
    IntegratedGraphics,
    MiniPc,
    Handheld,
    Workstation,
    Unknown,
}

impl DeviceClass {
    pub fn is_portable(self) -> bool {
        matches!(
            self,
            DeviceClass::BudgetLaptop | DeviceClass::GamingLaptop | DeviceClass::Handheld
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Ac,
    Battery,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayInfo {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: GpuVendor,
    pub dedicated_vram_mb: u64,
    pub integrated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature_level: Option<String>,
}

/// A measurement interface the platform actually exposes. `None` elsewhere means "unavailable",
/// never "zero".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorCapability {
    CpuTemperature,
    GpuTemperature,
    PackagePower,
    FramePresentEvents,
    GpuUtilisation,
    CpuUtilisation,
}

/// Everything TaxScan observed, plus how it observed it. `provenance` records which interface
/// produced each group so the UI can label estimates instead of presenting them as measurements.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareProfile {
    pub captured_at_unix: u64,
    pub os_name: String,
    pub os_version: String,
    pub os_build: String,
    pub arch: Arch,
    pub cpu_name: String,
    pub physical_cores: u16,
    pub logical_cores: u16,
    /// Instruction-set features relevant to compatibility checks, lowercase, e.g. `avx2`.
    pub cpu_features: Vec<String>,
    pub gpus: Vec<GpuInfo>,
    pub system_ram_mb: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<DisplayInfo>,
    pub device_class: DeviceClass,
    pub power_source: PowerSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_percent: Option<u8>,
    pub sensors: Vec<SensorCapability>,
    pub provenance: Vec<String>,
}

impl HardwareProfile {
    /// A profile with explicit unknowns. Used when detection partially fails: the engine is
    /// allowed to reason less, but never to invent data.
    pub fn unknown() -> Self {
        HardwareProfile {
            captured_at_unix: now_unix(),
            os_name: "unknown".into(),
            os_version: "unknown".into(),
            os_build: "unknown".into(),
            arch: Arch::Unknown,
            cpu_name: "unknown".into(),
            physical_cores: 0,
            logical_cores: 0,
            cpu_features: Vec::new(),
            gpus: Vec::new(),
            system_ram_mb: 0,
            display: None,
            device_class: DeviceClass::Unknown,
            power_source: PowerSource::Unknown,
            battery_percent: None,
            sensors: Vec::new(),
            provenance: vec!["no supported detection interface available".into()],
        }
    }

    /// The adapter that drives the primary display, if identifiable. Discrete adapters win over
    /// integrated ones because most laptops render on the discrete GPU.
    pub fn primary_gpu(&self) -> Option<&GpuInfo> {
        let discrete = self.gpus.iter().filter(|g| !g.integrated).max_by_key(|g| g.dedicated_vram_mb);
        discrete.or_else(|| self.gpus.iter().max_by_key(|g| g.dedicated_vram_mb))
    }

    pub fn total_vram_mb(&self) -> u64 {
        self.gpus.iter().filter(|g| !g.integrated).map(|g| g.dedicated_vram_mb).max().unwrap_or(0)
    }

    pub fn has_sensor(&self, c: SensorCapability) -> bool {
        self.sensors.contains(&c)
    }
}

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingCategory {
    RenderingResolution,
    ResolutionScale,
    Textures,
    Shadows,
    Lighting,
    Reflections,
    AmbientOcclusion,
    AntiAliasing,
    Particles,
    Volumetrics,
    CrowdDensity,
    Foliage,
    DrawDistance,
    PostProcessing,
    MotionBlur,
    DepthOfField,
    RayTracing,
    Upscaling,
    FrameGeneration,
    FrameRateLimit,
    GraphicsApi,
    Other,
}

impl SettingCategory {
    /// Short human label used in the interface and in sorted proposal lists.
    pub fn label(self) -> &'static str {
        match self {
            SettingCategory::RenderingResolution => "Rendering resolution",
            SettingCategory::ResolutionScale => "Resolution scaling",
            SettingCategory::Textures => "Textures",
            SettingCategory::Shadows => "Shadows",
            SettingCategory::Lighting => "Lighting",
            SettingCategory::Reflections => "Reflections",
            SettingCategory::AmbientOcclusion => "Ambient occlusion",
            SettingCategory::AntiAliasing => "Anti-aliasing",
            SettingCategory::Particles => "Particle effects",
            SettingCategory::Volumetrics => "Volumetric effects",
            SettingCategory::CrowdDensity => "Crowd density",
            SettingCategory::Foliage => "Foliage",
            SettingCategory::DrawDistance => "Draw distance",
            SettingCategory::PostProcessing => "Post-processing",
            SettingCategory::MotionBlur => "Motion blur",
            SettingCategory::DepthOfField => "Depth of field",
            SettingCategory::RayTracing => "Ray tracing",
            SettingCategory::Upscaling => "Upscaling",
            SettingCategory::FrameGeneration => "Frame generation",
            SettingCategory::FrameRateLimit => "Frame-rate limit",
            SettingCategory::GraphicsApi => "Graphics API",
            SettingCategory::Other => "Other",
        }
    }
}

/// The permitted domain of a setting. A value outside its domain is rejected by TaxShield,
/// not clamped: silently clamping would apply a change the user never approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SettingKind {
    /// Ordered quality level, `min..=max`, where a higher level costs more.
    Quality { min: u8, max: u8 },
    Integer { min: i64, max: i64 },
    Boolean,
    Choice { options: Vec<String> },
}

impl SettingKind {
    pub fn accepts(&self, value: &SettingValue) -> bool {
        match (self, value) {
            (SettingKind::Quality { min, max }, SettingValue::Quality(v)) => *v >= *min && *v <= *max,
            (SettingKind::Integer { min, max }, SettingValue::Integer(v)) => *v >= *min && *v <= *max,
            (SettingKind::Boolean, SettingValue::Boolean(_)) => true,
            (SettingKind::Choice { options }, SettingValue::Choice(v)) => {
                options.iter().any(|o| o.eq_ignore_ascii_case(v))
            }
            _ => false,
        }
    }

    /// Highest value of the domain, used as the starting point when restoring quality.
    pub fn best(&self) -> Option<SettingValue> {
        match self {
            SettingKind::Quality { max, .. } => Some(SettingValue::Quality(*max)),
            SettingKind::Integer { max, .. } => Some(SettingValue::Integer(*max)),
            SettingKind::Boolean => Some(SettingValue::Boolean(true)),
            SettingKind::Choice { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum SettingValue {
    Quality(u8),
    Integer(i64),
    Boolean(bool),
    Choice(String),
}

impl SettingValue {
    /// Serialised exactly as a game configuration file expects it: integers for ordered
    /// qualities, `1`/`0` for flags, and the option verbatim for enumerated choices.
    pub fn config_text(&self) -> String {
        match self {
            SettingValue::Quality(v) => v.to_string(),
            SettingValue::Integer(v) => v.to_string(),
            SettingValue::Boolean(b) => if *b { "1".into() } else { "0".into() },
            SettingValue::Choice(s) => s.clone(),
        }
    }

    pub fn label(&self) -> String {
        match self {
            SettingValue::Quality(v) => format!("level {v}"),
            SettingValue::Integer(v) => v.to_string(),
            SettingValue::Boolean(b) => if *b { "on".into() } else { "off".into() },
            SettingValue::Choice(s) => s.clone(),
        }
    }
}

/// A game-adaptable setting. `gpu_cost`/`cpu_cost` are relative 0..=10 weights used by TaxPort to
/// order reductions by measured relevance, not by absolute milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingSpec {
    pub id: String,
    pub label: String,
    pub category: SettingCategory,
    /// Key name inside the documented configuration file's section.
    pub key: String,
    pub kind: SettingKind,
    #[serde(default)]
    pub gpu_cost: u8,
    #[serde(default)]
    pub cpu_cost: u8,
    /// When false, the setting is advisory only: TaxPatcher never writes it.
    #[serde(default = "default_true")]
    pub writable: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Automatic,
    Balanced,
    LowSpec,
    Potato,
    Survival,
    Advanced,
}

impl Preset {
    /// Ordering used by the engine when choosing how far to reduce a quality ladder.
    /// `Automatic` behaves like `Balanced` until measurements exist.
    pub fn severity(self) -> u8 {
        match self {
            Preset::Automatic | Preset::Balanced => 1,
            Preset::LowSpec => 2,
            Preset::Potato => 3,
            Preset::Survival => 4,
            Preset::Advanced => 0,
        }
    }

    pub fn parse(s: &str) -> Option<Preset> {
        match s.to_ascii_lowercase().as_str() {
            "automatic" | "auto" => Some(Preset::Automatic),
            "balanced" => Some(Preset::Balanced),
            "low-spec" | "lowspec" | "low_spec" => Some(Preset::LowSpec),
            "potato" => Some(Preset::Potato),
            "survival" => Some(Preset::Survival),
            "advanced" => Some(Preset::Advanced),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Preset::Automatic => "Automatic",
            Preset::Balanced => "Balanced",
            Preset::LowSpec => "Low-Spec",
            Preset::Potato => "Potato",
            Preset::Survival => "Survival",
            Preset::Advanced => "Advanced Custom",
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Bottlenecks and plans
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bottleneck {
    Gpu,
    Cpu,
    Vram,
    SystemMemory,
    Storage,
    Thermal,
    Power,
    Unsupported,
    Unknown,
}

impl Bottleneck {
    pub fn label(self) -> &'static str {
        match self {
            Bottleneck::Gpu => "Graphics processing",
            Bottleneck::Cpu => "Processor",
            Bottleneck::Vram => "Dedicated graphics memory",
            Bottleneck::SystemMemory => "System memory",
            Bottleneck::Storage => "Storage",
            Bottleneck::Thermal => "Thermal throttling",
            Bottleneck::Power => "Power limit",
            Bottleneck::Unsupported => "Unsupported hardware requirement",
            Bottleneck::Unknown => "Unknown",
        }
    }
}

/// Reasoning shown to the user. `confidence` expresses how much of the conclusion rests on
/// observed capability versus inference, and is never presented as a measured score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    pub primary: Bottleneck,
    pub confidence: f32,
    pub reasons: Vec<String>,
    pub hard_blockers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedChange {
    pub setting_id: String,
    pub label: String,
    pub category: SettingCategory,
    pub before: Option<SettingValue>,
    pub after: SettingValue,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptimizationPlan {
    pub game_id: String,
    pub game_title: String,
    pub build: String,
    pub preset: Preset,
    pub target_fps: u32,
    pub hardware_fingerprint: String,
    pub assessment: Assessment,
    pub changes: Vec<ProposedChange>,
    pub notes: Vec<String>,
}

impl OptimizationPlan {
    /// Whether applying this plan is expected to change anything at all.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}
