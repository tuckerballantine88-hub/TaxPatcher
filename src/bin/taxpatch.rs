//! `taxpatch` — the reference harness for TaxPatcher's core.
//!
//! Every command reads or writes JSON so the desktop interface can call it directly and tests
//! can assert on its output. Nothing here contacts a network, elevates privileges or touches a
//! protected process.

use std::error::Error;
use std::path::{Path, PathBuf};

use taxpatcher_core::bench::{self, Provenance};
use taxpatcher_core::compat::{CompatDb, ConfigFormat, GameRecord};
use taxpatcher_core::engine::{self, PlanInput};
use taxpatcher_core::games;
use taxpatcher_core::ini::IniDocument;
use taxpatcher_core::model::{
    HardwareProfile, OptimizationPlan, Preset, SettingValue,
};
use taxpatcher_core::patch;
use taxpatcher_core::policy::{self, Elevation, Operation, Request};
use taxpatcher_core::scan;
use taxpatcher_core::vault::Vault;

/// The compatibility database ships inside the binary: the application validates its own bundled
/// data on every start instead of trusting a file it happens to find next to itself.
const BUNDLED_DB: &str = include_str!("../../compatibility/compat.json");

type Cli = Result<i32, Box<dyn Error>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match dispatch(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("taxpatch: {e}");
            2
        }
    };
    std::process::exit(code);
}

fn dispatch(args: &[String]) -> Cli {
    let Some(command) = args.first().map(|s| s.as_str()) else {
        print_help();
        return Ok(2);
    };
    match command {
        "scan" => cmd_scan(&args[1..]),
        "games" => cmd_games(&args[1..]),
        "compat" => cmd_compat(&args[1..]),
        "plan" => cmd_plan(&args[1..]),
        "apply" => cmd_apply(&args[1..]),
        "restore" => cmd_restore(&args[1..]),
        "vault" => cmd_vault(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "patch" => cmd_patch(&args[1..]),
        "self-check" => cmd_self_check(),
        "version" => {
            println!(
                "{} {} (core {})",
                taxpatcher_core::PRODUCT,
                taxpatcher_core::RELEASE,
                taxpatcher_core::version()
            );
            Ok(0)
        }
        "-h" | "--help" | "help" => {
            print_help();
            Ok(0)
        }
        other => Err(format!("unknown command '{other}'; run 'taxpatch help'").into()),
    }
}

fn print_help() {
    println!("taxpatch — TaxPatcher reference harness\n");
    println!("  scan [--pretty] [--fixture profile.json]");
    println!("  games [--pretty]");
    println!("  compat <game id> [--build <build>]");
    println!("  plan <game id> --preset <preset> --target <fps> [--build <build>] [--fixture profile.json]");
    println!("  apply <plan.json> --approve <plan digest> --game-dir <dir> [--root <data dir>]");
    println!("  restore (--tx <id> | --last | --all) [--force] [--root <data dir>]");
    println!("  vault list [--root <data dir>]");
    println!("  bench summarise --frames <csv|json> --target <fps> [--provenance measured|simulated]");
    println!("  bench compare <baseline.json> <candidate.json>");
    println!("  patch validate <file.taxpatch>");
    println!("  self-check");
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn pretty(args: &[String]) -> bool {
    has(args, "--pretty")
}

fn positional(args: &[String]) -> Vec<&str> {
    args.iter()
        .enumerate()
        .filter(|(i, a)| {
            !a.starts_with("--")
                && !matches!(i.checked_sub(1).and_then(|j| args.get(j)), Some(prev) if prev.starts_with("--"))
        })
        .map(|(_, a)| a.as_str())
        .collect()
}

fn db() -> Result<CompatDb, Box<dyn Error>> {
    Ok(CompatDb::parse(BUNDLED_DB)?)
}

fn default_root() -> PathBuf {
    if let Some(v) = std::env::var_os("TAXPATCHER_DATA") {
        return PathBuf::from(v);
    }
    #[cfg(windows)]
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p).join("TaxPatcher");
    }
    #[cfg(not(windows))]
    if let Some(h) = std::env::var_os("HOME") {
        return PathBuf::from(h).join(".local").join("share").join("taxpatcher");
    }
    PathBuf::from("taxpatcher-data")
}

fn root_from(args: &[String]) -> PathBuf {
    flag(args, "--root").map(PathBuf::from).unwrap_or_else(default_root)
}

fn print_json<T: serde::Serialize>(value: &T, pretty: bool) -> Cli {
    let text = if pretty {
        serde_json::to_string_pretty(value)?
    } else {
        serde_json::to_string(value)?
    };
    println!("{text}");
    Ok(0)
}

fn cmd_scan(args: &[String]) -> Cli {
    let detection = match flag(args, "--fixture") {
        Some(path) => {
            let text = std::fs::read_to_string(path)?;
            let hardware = scan::from_json(&text)?;
            scan::Detection {
                hardware,
                methods: vec![format!("profile loaded from {path}")],
                warnings: vec!["this is a supplied profile, not a detection of this machine".into()],
            }
        }
        None => scan::detect(),
    };
    print_json(&detection, pretty(args))
}

fn cmd_games(args: &[String]) -> Cli {
    let db = db()?;
    let discovery = games::discover(Some(&db));
    print_json(&discovery, pretty(args))
}

fn cmd_compat(args: &[String]) -> Cli {
    let Some(id) = positional(args).first().copied() else {
        return Err("compat needs a game id".into());
    };
    let db = db()?;
    let record = db.find(id).ok_or_else(|| format!("unknown game '{id}'"))?;
    let build = flag(args, "--build")
        .map(|s| s.to_string())
        .unwrap_or_else(|| record.builds.first().cloned().unwrap_or_else(|| "unknown".into()));
    let report = serde_json::json!({
        "id": record.id,
        "title": record.title,
        "store": record.store,
        "anticheat": record.anticheat,
        "builds": record.builds,
        "queried_build": build,
        "capabilities": record.capabilities(&build),
        "settings": record.settings,
        "evidence": record.evidence,
        "notes": record.notes,
    });
    print_json(&report, pretty(args))
}

fn cmd_plan(args: &[String]) -> Cli {
    let Some(id) = positional(args).first().copied() else {
        return Err("plan needs a game id".into());
    };
    let preset = flag(args, "--preset").unwrap_or("balanced");
    let preset = Preset::parse(preset).ok_or_else(|| format!("unknown preset '{preset}'"))?;
    let target: u32 = flag(args, "--target")
        .ok_or_else(|| "plan needs --target <fps>".to_string())?
        .parse()
        .map_err(|_| "target must be a whole number".to_string())?;

    let db = db()?;
    let record = db.find(id).ok_or_else(|| format!("unknown game '{id}'"))?;
    let build = flag(args, "--build")
        .map(|s| s.to_string())
        .unwrap_or_else(|| record.builds.first().cloned().unwrap_or_else(|| "unknown".into()));

    let hardware: HardwareProfile = match flag(args, "--fixture") {
        Some(path) => scan::from_json(&std::fs::read_to_string(path)?)?,
        None => scan::detect().hardware,
    };

    let plan = engine::build_plan(PlanInput { record, build: &build, hardware: &hardware, preset, target_fps: target })?;
    let digest = engine::plan_digest(&plan);
    let mut value = serde_json::to_value(&plan)?;
    if let Some(object) = value.as_object_mut() {
        object.insert("plan_digest".into(), serde_json::json!(digest));
        object.insert("hardware_methods".into(), serde_json::json!(hardware.provenance));
    }
    print_json(&value, pretty(args))
}

fn resolve_config(record: &GameRecord, game_dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let config = record.config.as_ref().ok_or("record declares no configuration layout")?;
    if config.format != ConfigFormat::Ini {
        return Err(format!("unsupported configuration format {:?}", config.format).into());
    }
    taxpatcher_core::compat::validate_relative_path(&config.relative_path)
        .map_err(|e| format!("invalid configuration path: {e}"))?;
    let root = game_dir.canonicalize()?;
    let target = root.join(&config.relative_path);
    let target_parent = target.parent().ok_or("configuration path has no directory")?.canonicalize()?;
    if !target_parent.starts_with(&root) {
        return Err("configuration path resolves outside the game directory".into());
    }
    if !target.is_file() {
        return Err(format!("{} does not exist", target.display()).into());
    }
    Ok(target)
}

fn cmd_apply(args: &[String]) -> Cli {
    let Some(plan_path) = positional(args).first().copied() else {
        return Err("apply needs a plan file".into());
    };
    let approve = flag(args, "--approve").ok_or("apply requires --approve <plan digest>")?;
    let game_dir = PathBuf::from(flag(args, "--game-dir").ok_or("apply requires --game-dir")?);

    let plan: OptimizationPlan = serde_json::from_str(&std::fs::read_to_string(plan_path)?)?;
    let digest = engine::plan_digest(&plan);
    if digest != approve {
        return Err(format!(
            "approval does not match this plan: the file's digest is {digest}. Nothing was changed."
        )
        .into());
    }

    let db = db()?;
    let record = db.find(&plan.game_id).ok_or_else(|| format!("unknown game '{}'", plan.game_id))?;
    let config = record.config.clone().ok_or("record declares no configuration layout")?;
    let target = resolve_config(record, &game_dir)?;

    let vault = Vault::open(&root_from(args))?;
    let mut tx = vault.begin(&format!("{} {}", plan.game_title, plan.preset.label()), Some(&plan.game_id), Some(&plan.build), Some(&digest))?;

    let mut applied = Vec::new();
    let mut skipped = Vec::new();

    for change in &plan.changes {
        let outcome = (|| -> Result<(), Box<dyn Error>> {
            let text = std::fs::read_to_string(&target)?;
            let mut document = IniDocument::parse(&text)?;
            let before = document.get(&config.section, &record_key(record, &change.setting_id)?);
            let new_text = change.after.config_text();
            if before.as_deref() == Some(new_text.as_str()) {
                skipped.push(serde_json::json!({
                    "setting": change.setting_id,
                    "reason": "already at the proposed value",
                }));
                return Ok(());
            }
            let permission = policy::review(Request {
                record,
                build: &plan.build,
                operation: Operation::WriteGameSetting { setting_id: &change.setting_id, value: &change.after },
                approved: true,
            })?;
            if permission.elevation != Elevation::User {
                return Err("this operation requires elevation and is refused by the user-scoped harness".into());
            }
            document.set(&config.section, &record_key(record, &change.setting_id)?, &new_text)?;
            let rendered = document.render();
            let staged = vault.stage(&mut tx, &target)?;
            vault.write(
                &mut tx,
                &staged,
                &change.setting_id,
                before.clone(),
                &new_text,
                &rendered,
            )?;
            applied.push(serde_json::json!({
                "setting": change.setting_id,
                "key": record_key(record, &change.setting_id)?,
                "from": before,
                "to": new_text,
            }));
            Ok(())
        })();
        if let Err(e) = outcome {
            vault.fail(&mut tx)?;
            return Err(format!("stopped at '{}': {e}; earlier changes remain in transaction {} and can be restored", change.setting_id, tx.id).into());
        }
    }

    vault.complete(&mut tx)?;
    let report = serde_json::json!({
        "transaction": tx.id,
        "game": plan.game_id,
        "build": plan.build,
        "target": target.display().to_string(),
        "applied": applied,
        "skipped": skipped,
        "restore": format!("taxpatch restore --tx {}", tx.id),
    });
    print_json(&report, pretty(args))
}

fn record_key<'a>(record: &'a GameRecord, setting_id: &str) -> Result<&'a str, Box<dyn Error>> {
    Ok(record
        .setting(setting_id)
        .ok_or_else(|| format!("unknown setting '{setting_id}'"))?
        .key
        .as_str())
}

fn cmd_restore(args: &[String]) -> Cli {
    let vault = Vault::open(&root_from(args))?;
    let force = has(args, "--force");

    let ids: Vec<String> = if let Some(id) = flag(args, "--tx") {
        vec![id.to_string()]
    } else if has(args, "--all") {
        vault.list().into_iter().filter(|t| t.state == taxpatcher_core::vault::TxState::Completed).map(|t| t.id).collect()
    } else if has(args, "--last") {
        vault
            .list()
            .into_iter()
            .find(|t| t.state == taxpatcher_core::vault::TxState::Completed)
            .map(|t| vec![t.id])
            .unwrap_or_default()
    } else {
        return Err("restore needs --tx <id>, --last or --all".into());
    };

    let mut reports = Vec::new();
    for id in ids {
        reports.push(vault.restore(&id, force)?);
    }
    print_json(&serde_json::json!({ "reports": reports }), pretty(args))
}

fn cmd_vault(args: &[String]) -> Cli {
    let Some(sub) = positional(args).first().copied() else {
        return Err("vault needs 'list'".into());
    };
    if sub != "list" {
        return Err(format!("unknown vault subcommand '{sub}'").into());
    }
    let vault = Vault::open(&root_from(args))?;
    let usage = vault.usage();
    let transactions: Vec<serde_json::Value> = vault
        .list()
        .into_iter()
        .map(|t| {
            serde_json::json!({
                "id": t.id,
                "created_unix": t.created_unix,
                "label": t.label,
                "game": t.game_id,
                "state": t.state,
                "steps": t.steps.len(),
                "applied_steps": t.steps.iter().filter(|s| s.applied).count(),
                "interrupted": t.state == taxpatcher_core::vault::TxState::Open && !t.steps.is_empty(),
            })
        })
        .collect();
    print_json(&serde_json::json!({ "root": vault.root().display().to_string(), "usage": usage, "transactions": transactions }), pretty(args))
}

fn cmd_bench(args: &[String]) -> Cli {
    let Some(sub) = positional(args).first().copied() else {
        return Err("bench needs 'summarise' or 'compare'".into());
    };
    match sub {
        "summarise" => {
            let frames_path = flag(args, "--frames").ok_or("bench summarise needs --frames <csv|json>")?;
            let target: u32 = flag(args, "--target").ok_or("bench summarise needs --target <fps>")?.parse()?;
            let provenance = match flag(args, "--provenance").unwrap_or("measured") {
                "measured" => Provenance::Measured,
                "estimated" => Provenance::Estimated,
                "simulated" => Provenance::Simulated,
                other => return Err(format!("unknown provenance '{other}'").into()),
            };
            let text = std::fs::read_to_string(frames_path)?;
            let frames = if frame_file_is_json(frames_path) {
                serde_json::from_str::<Vec<f64>>(&text)?
            } else {
                bench::parse_presentmon_csv(&text)?
            };
            let summary = bench::summarize(&frames, target)?;
            let verdict = bench::evaluate(&summary, target);
            print_json(&serde_json::json!({ "provenance": provenance, "summary": summary, "verdict": verdict }), pretty(args))
        }
        "compare" => {
            let files = positional(args);
            if files.len() < 3 {
                return Err("bench compare needs a baseline and a candidate record".into());
            }
            let baseline: bench::RunRecord = serde_json::from_str(&std::fs::read_to_string(files[1])?)?;
            let candidate: bench::RunRecord = serde_json::from_str(&std::fs::read_to_string(files[2])?)?;
            let comparison = bench::compare(&baseline, &candidate);
            print_json(&comparison, pretty(args))
        }
        other => Err(format!("unknown bench subcommand '{other}'").into()),
    }
}

fn frame_file_is_json(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".json")
}

fn cmd_patch(args: &[String]) -> Cli {
    let Some(sub) = positional(args).first().copied() else {
        return Err("patch needs 'validate'".into());
    };
    let file = positional(args).get(1).copied();
    match sub {
        "validate" => {
            let path = file.ok_or("patch validate needs a file")?;
            let db = db()?;
            let text = std::fs::read_to_string(path)?;
            let validated = patch::parse(&text, &db)?;
            print_json(
                &serde_json::json!({
                    "valid": true,
                    "game": validated.record_id,
                    "digest": validated.digest,
                    "settings": validated.payload.settings,
                    "builds": validated.payload.game.builds,
                    "notes": validated.notes,
                }),
                pretty(args),
            )
        }
        other => Err(format!("unknown patch subcommand '{other}'").into()),
    }
}

/// Exercises the pipeline against an internal fixture: policy denial, plan generation, a real
/// edit through the vault and a conflict-aware restore. Used by CI and by the desktop diagnostic
/// view; it does not touch any real game.
fn cmd_self_check() -> Cli {
    use taxpatcher_core::compat::{Classification, ConfigLayout, EvidenceRef, HardwareRequirements};
    use taxpatcher_core::model::{Arch, DeviceClass, GpuInfo, GpuVendor, PowerSource, SettingCategory, SettingKind, SettingSpec};

    let db = db()?;
    let record = GameRecord {
        id: "self-check".into(),
        title: "Self Check".into(),
        store: "manual".into(),
        builds: vec!["1.0".into()],
        classification: Classification::Full,
        anticheat: None,
        config: Some(ConfigLayout { relative_path: "settings/graphics.ini".into(), format: ConfigFormat::Ini, section: "Graphics".into() }),
        settings: vec![SettingSpec {
            id: "shadows".into(),
            label: "Shadows".into(),
            category: SettingCategory::Shadows,
            key: "ShadowQuality".into(),
            kind: SettingKind::Quality { min: 0, max: 3 },
            gpu_cost: 6,
            cpu_cost: 1,
            writable: true,
        }],
        evidence: vec![EvidenceRef { note: "self check".into(), date: "2026-01-01".into(), verified: true }],
        requirements: HardwareRequirements::default(),
        capture_allowed: false,
        overlay_allowed: false,
        benchmark_allowed: false,
        monitoring_allowed: false,
        notes: vec![],
    };

    let hardware = HardwareProfile {
        captured_at_unix: 1,
        os_name: "Windows".into(),
        os_version: "10.0".into(),
        os_build: "26100".into(),
        arch: Arch::X86_64,
        cpu_name: "self check".into(),
        physical_cores: 4,
        logical_cores: 8,
        cpu_features: vec!["sse2".into()],
        gpus: vec![GpuInfo { name: "self check gpu".into(), vendor: GpuVendor::Intel, dedicated_vram_mb: 2048, integrated: true, driver_version: None, feature_level: None }],
        system_ram_mb: 8192,
        display: None,
        device_class: DeviceClass::BudgetLaptop,
        power_source: PowerSource::Ac,
        battery_percent: None,
        sensors: vec![],
        provenance: vec!["self check".into()],
    };

    let dir = std::env::temp_dir().join(format!("taxpatcher-selfcheck-{}-{}", std::process::id(), taxpatcher_core::model::now_unix()));
    std::fs::create_dir_all(dir.join("settings"))?;
    let config = dir.join("settings").join("graphics.ini");
    std::fs::write(&config, "[Graphics]\r\nShadowQuality=3\r\n")?;

    let mut checks = serde_json::Map::new();
    checks.insert("bundled_database".into(), serde_json::json!(format!("{} records parsed", db.games.len())));

    let denial = policy::review(Request {
        record: &record,
        build: "1.0",
        operation: Operation::WriteGameSetting { setting_id: "shadows", value: &SettingValue::Quality(1) },
        approved: false,
    });
    checks.insert("unapproved_change_denied".into(), serde_json::json!(denial.is_err()));

    let plan = engine::build_plan(PlanInput { record: &record, build: "1.0", hardware: &hardware, preset: Preset::LowSpec, target_fps: 60 })?;
    checks.insert("plan_generated".into(), serde_json::json!(plan.changes.len()));

    let vault = Vault::open(&dir)?;
    let mut tx = vault.begin("self-check", Some("self-check"), Some("1.0"), Some(&engine::plan_digest(&plan)))?;
    let text = std::fs::read_to_string(&config)?;
    let mut document = IniDocument::parse(&text)?;
    let before = document.get("Graphics", "ShadowQuality");
    document.set("Graphics", "ShadowQuality", "1")?;
    let staged = vault.stage(&mut tx, &config)?;
    vault.write(&mut tx, &staged, "shadows", before, "1", &document.render())?;
    vault.complete(&mut tx)?;
    let after = IniDocument::parse(&std::fs::read_to_string(&config)?)?.get("Graphics", "ShadowQuality");
    checks.insert("change_applied".into(), serde_json::json!(after.as_deref() == Some("1")));

    let report = vault.restore(&tx.id, false)?;
    let restored = IniDocument::parse(&std::fs::read_to_string(&config)?)?.get("Graphics", "ShadowQuality");
    checks.insert("restored".into(), serde_json::json!(restored.as_deref() == Some("3") && report.conflicts.is_empty()));

    let frames: Vec<f64> = (0..600).map(|_| 16.0).collect();
    let summary = bench::summarize(&frames, 60)?;
    checks.insert("benchmark_summary".into(), serde_json::json!(format!("{:.2} FPS average", summary.average_fps)));

    let _ = std::fs::remove_dir_all(&dir);
    print_json(&serde_json::json!({ "checks": checks }), true)
}
