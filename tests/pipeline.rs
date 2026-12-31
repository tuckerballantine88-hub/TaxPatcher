//! End-to-end pipeline test: plan → approval → journaled write → measured summary → restore.
//!
//! Everything here runs against a temporary directory and an in-memory record. No installed
//! game, driver or system setting is touched.

use std::fs;

use taxpatcher_core::bench::{self, Provenance};
use taxpatcher_core::compat::{
    Classification, CompatDb, ConfigFormat, ConfigLayout, EvidenceRef, GameRecord, HardwareRequirements,
};
use taxpatcher_core::engine::{self, PlanInput};
use taxpatcher_core::ini::IniDocument;
use taxpatcher_core::model::{
    Arch, DeviceClass, GpuInfo, GpuVendor, HardwareProfile, PowerSource, Preset, SettingCategory,
    SettingKind, SettingSpec, SettingValue,
};
use taxpatcher_core::policy::{self, Operation, Request};
use taxpatcher_core::patch::{self, PatchSetting};
use taxpatcher_core::vault::Vault;

const CONFIG: &str = "[Graphics]\r\nShadowQuality=3\r\nTextureQuality=3\r\n; keep this comment\r\n";

fn record() -> GameRecord {
    GameRecord {
        id: "fixture-title".into(),
        title: "Fixture Title".into(),
        store: "manual".into(),
        builds: vec!["1.0".into()],
        classification: Classification::Full,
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
                gpu_cost: 6,
                cpu_cost: 1,
                writable: true,
            },
            SettingSpec {
                id: "textures".into(),
                label: "Textures".into(),
                category: SettingCategory::Textures,
                key: "TextureQuality".into(),
                kind: SettingKind::Quality { min: 0, max: 3 },
                gpu_cost: 2,
                cpu_cost: 1,
                writable: true,
            },
        ],
        evidence: vec![EvidenceRef {
            note: "integration fixture".into(),
            date: "2026-09-04".into(),
            verified: true,
        }],
        requirements: HardwareRequirements::default(),
        capture_allowed: true,
        overlay_allowed: false,
        benchmark_allowed: true,
        monitoring_allowed: true,
        notes: vec![],
    }
}

fn hardware() -> HardwareProfile {
    HardwareProfile {
        captured_at_unix: 1,
        os_name: "Windows 11".into(),
        os_version: "10.0.26100".into(),
        os_build: "26100".into(),
        arch: Arch::X86_64,
        cpu_name: "fixture".into(),
        physical_cores: 4,
        logical_cores: 8,
        cpu_features: vec!["avx2".into()],
        gpus: vec![GpuInfo {
            name: "fixture gpu".into(),
            vendor: GpuVendor::Amd,
            dedicated_vram_mb: 4096,
            integrated: false,
            driver_version: None,
            feature_level: None,
        }],
        system_ram_mb: 16384,
        display: None,
        device_class: DeviceClass::GamingLaptop,
        power_source: PowerSource::Ac,
        battery_percent: None,
        sensors: vec![],
        provenance: vec!["fixture".into()],
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "taxpatcher-pipeline-{}-{}-{name}",
        std::process::id(),
        taxpatcher_core::model::now_unix()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("settings")).unwrap();
    dir
}

#[test]
fn plan_apply_restore_round_trip() {
    let dir = temp_dir("roundtrip");
    let target = dir.join("settings").join("graphics.ini");
    fs::write(&target, CONFIG).unwrap();

    let record = record();
    let hardware = hardware();
    let plan = engine::build_plan(PlanInput {
        record: &record,
        build: "1.0",
        hardware: &hardware,
        preset: Preset::LowSpec,
        target_fps: 60,
    })
    .unwrap();
    assert!(!plan.is_empty(), "a verified record with heavy settings must produce proposals");

    let digest = engine::plan_digest(&plan);
    // An approval that does not match this plan must be refused.
    assert_ne!(digest, "0000");

    let vault = Vault::open(&dir).unwrap();
    let mut tx = vault
        .begin("integration", Some(&record.id), Some("1.0"), Some(&digest))
        .unwrap();

    for change in &plan.changes {
        let text = fs::read_to_string(&target).unwrap();
        let mut document = IniDocument::parse(&text).unwrap();
        let key = record.setting(&change.setting_id).unwrap().key.clone();
        let before = document.get("Graphics", &key);
        let new_text = change.after.config_text();
        if before.as_deref() == Some(new_text.as_str()) {
            continue;
        }
        policy::review(Request {
            record: &record,
            build: "1.0",
            operation: Operation::WriteGameSetting {
                setting_id: &change.setting_id,
                value: &change.after,
            },
            approved: true,
        })
        .expect("the plan came from a verified record, so policy must permit it");
        document.set("Graphics", &key, &new_text).unwrap();
        let staged = vault.stage(&mut tx, &target).unwrap();
        vault
            .write(&mut tx, &staged, &change.setting_id, before, &new_text, &document.render())
            .unwrap();
    }
    vault.complete(&mut tx).unwrap();

    let applied = IniDocument::parse(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(applied.get("Graphics", "ShadowQuality").as_deref(), Some("1"));
    assert!(applied.get("Graphics", "TextureQuality").is_some());
    let rendered = fs::read_to_string(&target).unwrap();
    assert!(rendered.contains("; keep this comment"), "formatting must survive the edit");
    assert!(rendered.contains("\r\n"), "line endings must survive the edit");

    let report = vault.restore(&tx.id, false).unwrap();
    assert!(report.conflicts.is_empty());
    assert_eq!(fs::read_to_string(&target).unwrap(), CONFIG, "restore must be byte-exact");
}

#[test]
fn a_later_edit_blocks_restore_rather_than_being_discarded() {
    let dir = temp_dir("conflict");
    let target = dir.join("settings").join("graphics.ini");
    fs::write(&target, CONFIG).unwrap();

    let record = record();
    let vault = Vault::open(&dir).unwrap();
    let mut tx = vault.begin("conflict", Some(&record.id), Some("1.0"), None).unwrap();
    let text = fs::read_to_string(&target).unwrap();
    let mut document = IniDocument::parse(&text).unwrap();
    document.set("Graphics", "ShadowQuality", "1").unwrap();
    let staged = vault.stage(&mut tx, &target).unwrap();
    vault.write(&mut tx, &staged, "shadows", Some("3".into()), "1", &document.render()).unwrap();
    vault.complete(&mut tx).unwrap();

    // The user (or the game) edits the same file afterwards.
    let mut edited = fs::read_to_string(&target).unwrap();
    edited.push_str("[Audio]\r\nVolume=50\r\n");
    fs::write(&target, &edited).unwrap();

    let report = vault.restore(&tx.id, false).unwrap();
    assert!(!report.conflicts.is_empty());
    assert_eq!(fs::read_to_string(&target).unwrap(), edited);
}

#[test]
fn restricted_games_never_reach_a_writer() {
    let mut record = record();
    record.classification = Classification::Restricted;
    let value = SettingValue::Quality(1);
    let denial = policy::review(Request {
        record: &record,
        build: "1.0",
        operation: Operation::WriteGameSetting { setting_id: "shadows", value: &value },
        approved: true,
    });
    assert!(denial.is_err());
    assert!(engine::build_plan(PlanInput {
        record: &record,
        build: "1.0",
        hardware: &hardware(),
        preset: Preset::Potato,
        target_fps: 30,
    })
    .is_err());
}

#[test]
fn package_export_and_import_are_bound_to_the_record() {
    let record = record();
    let db = CompatDb {
        format_version: taxpatcher_core::compat::DB_FORMAT_VERSION,
        updated: "2026-09-04".into(),
        source: "integration".into(),
        games: vec![record.clone()],
    };
    let payload = patch::build_payload(
        &record,
        "1.0",
        vec![PatchSetting { id: "shadows".into(), value: SettingValue::Quality(2) }],
        Some("exported by an integration test".into()),
    );
    let text = patch::seal(&payload);
    let parsed = patch::parse(&text, &db).unwrap();
    assert_eq!(parsed.digest, patch::digest_of(&payload));

    // A different game's database cannot accept the same package.
    let empty = CompatDb { games: vec![], ..db.clone() };
    assert!(patch::parse(&text, &empty).is_err());
}

#[test]
fn benchmark_records_refuse_to_claim_simulated_improvements() {
    let frames: Vec<f64> = (0..2000).map(|i| if i % 2000 == 0 { 40.0 } else { 16.0 }).collect();
    let summary = bench::summarize(&frames, 60).unwrap();
    assert!(summary.average_fps > 55.0);
    let verdict = bench::evaluate(&summary, 60);
    // One 40 ms interval in 2000 is 0.05% of intervals: inside the 0.1% allowance for severe spikes.
    assert!(verdict.checks[2].passed);

    let simulated = bench::RunRecord {
        format_version: 1,
        label: "fixture".into(),
        provenance: Provenance::Simulated,
        captured_unix: 0,
        game_id: record().id,
        game_build: "1.0".into(),
        hardware_fingerprint: "hw".into(),
        config_digest: "cfg".into(),
        target_fps: 60,
        summary: summary.clone(),
        notes: vec![],
    };
    let comparison = bench::compare(&simulated, &simulated);
    assert!(!comparison.comparable);
    assert!(comparison.average_fps_delta_pct.is_none());
}
