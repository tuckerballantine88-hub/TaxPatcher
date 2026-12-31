//! `taxpatch` — the reference harness for TaxPatcher's core.
//!
//! Every command reads or writes JSON so the desktop interface can call it directly and tests
//! can assert on its output. Nothing here contacts a network, elevates privileges or touches a
//! protected process.

use std::error::Error;
use std::path::{Path, PathBuf};

use taxpatcher_core::bench::{self, Provenance};
use taxpatcher_core::broker::{self, BrokerOp, GpuPreference, RequestDoc};
use taxpatcher_core::compat::{CompatDb, ConfigFormat, GameRecord};
use taxpatcher_core::dbupdate::{self, DbStore};
use taxpatcher_core::engine::{self, PlanInput};
use taxpatcher_core::etw;
use taxpatcher_core::games;
use taxpatcher_core::ini::IniDocument;
use taxpatcher_core::model::{
    now_unix, HardwareProfile, OptimizationPlan, Preset, SettingValue,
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
        "db" => cmd_db(&args[1..]),
        "elevate" => cmd_elevate(&args[1..]),
        "taxscale" => cmd_taxscale(&args[1..]),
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
    println!("  bench live --pid <pid> [--seconds <n>] [--target <fps>] [--game <id>] [--progress <file>] [--stop-file <file>]");
    println!("  db keygen | sign --seed <hex> --in <update.json> --out <signed.json>");
    println!("  db verify <file> | import <file> [--activate] | status");
    println!("  elevate power --scheme <guid> --plan <plan.json>");
    println!("  elevate gpu-pref --exe <path> --preference high|power|default --plan <plan.json>");
    println!("  elevate run <request.json> --approve <digest> | rollback --last | list");
    println!("  taxscale run (--hwnd <handle> | --title <exact title>) [--filter basic|sharp] [--output WxH] [--seconds <n>]");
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
        "live" => {
            let pid: u32 = flag(args, "--pid").ok_or("bench live needs --pid <process id>")?.parse()?;
            let seconds: u32 = flag(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(60);
            let target: u32 = flag(args, "--target").and_then(|s| s.parse().ok()).unwrap_or(60);
            let game_id = flag(args, "--game").unwrap_or("unknown");
            let build = flag(args, "--build").unwrap_or("unknown");

            // TaxShield still applies: a record that does not permit measurement blocks the run.
            let database = db()?;
            if let Some(record) = database.find(game_id) {
                policy::review(Request {
                    record,
                    build,
                    operation: Operation::StartBenchmark,
                    approved: true,
                })?;
            }

            let progress = flag(args, "--progress").map(PathBuf::from);
            let stop_file = flag(args, "--stop-file").map(PathBuf::from);
            let frames = etw::capture(pid, seconds, progress.as_deref(), stop_file.as_deref())?;
            if frames.is_empty() {
                return Err(
                    "no presentation events were recorded for that process; nothing is reported rather than a guess"
                        .into(),
                );
            }
            let summary = bench::summarize(&frames, target)?;
            let verdict = bench::evaluate(&summary, target);
            let record = bench::RunRecord {
                format_version: 1,
                label: "live ETW session".into(),
                provenance: Provenance::Measured,
                captured_unix: now_unix(),
                game_id: game_id.to_string(),
                game_build: build.to_string(),
                hardware_fingerprint: engine::hardware_fingerprint(&scan::detect().hardware),
                config_digest: "current".into(),
                target_fps: target,
                summary: summary.clone(),
                notes: vec![
                    "rendered presentation intervals read from the DXGI/D3D9 Present events of one process through a real-time ETW session; generated frames are not counted"
                        .into(),
                ],
            };
            let dir = root_from(args).join("bench");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{}-live.json", now_unix()));
            std::fs::write(&path, serde_json::to_string_pretty(&record)?)?;
            print_json(
                &serde_json::json!({
                    "record": record,
                    "verdict": verdict,
                    "intervals": frames.len(),
                    "saved": path.display().to_string(),
                }),
                pretty(args),
            )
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


// ---------------------------------------------------------------------------------------------
// Signed compatibility-database updates
// ---------------------------------------------------------------------------------------------

fn cmd_db(args: &[String]) -> Cli {
    let Some(sub) = positional(args).first().copied() else {
        return Err("db needs keygen, sign, verify, import or status".into());
    };
    match sub {
        "keygen" => {
            let key = ed25519_dalek::SigningKey::generate(&mut rand_core::OsRng);
            print_json(
                &serde_json::json!({
                    "seed_hex": dbupdate::encode_hex(&key.to_bytes()),
                    "public_key_hex": dbupdate::encode_hex(key.verifying_key().as_bytes()),
                    "note": "keep the seed offline; pin the public key in src/dbupdate.rs for a release",
                }),
                pretty(args),
            )
        }
        "sign" => {
            let seed_hex = flag(args, "--seed").ok_or("db sign needs --seed <hex>")?;
            let input = flag(args, "--in").ok_or("db sign needs --in <update.json>")?;
            let output = flag(args, "--out").ok_or("db sign needs --out <signed.json>")?;
            let seed_vec = dbupdate::decode_hex(seed_hex).ok_or("seed is not hexadecimal")?;
            let seed: [u8; 32] = seed_vec
                .as_slice()
                .try_into()
                .map_err(|_| "seed must be 32 bytes")?;
            let payload: dbupdate::UpdatePayload =
                serde_json::from_str(&std::fs::read_to_string(input)?)?;
            let signed = dbupdate::sign(&payload, &seed);
            std::fs::write(output, serde_json::to_string_pretty(&signed)?)?;
            print_json(
                &serde_json::json!({
                    "signed": output,
                    "public_key_hex": dbupdate::public_key_hex(&seed),
                    "pinned_key_hex": dbupdate::PINNED_PUBLIC_KEY_HEX,
                }),
                pretty(args),
            )
        }
        "verify" => {
            let file = positional(args)
                .get(1)
                .copied()
                .ok_or("db verify needs a signed update file")?;
            let payload = dbupdate::verify(&std::fs::read_to_string(file)?, dbupdate::PINNED_PUBLIC_KEY_HEX)?;
            let bundled = db()?;
            let changes = dbupdate::diff(&bundled, &payload.db);
            print_json(
                &serde_json::json!({
                    "verified": true,
                    "version": payload.version,
                    "issued": payload.issued,
                    "mechanisms": payload.mechanisms,
                    "records": payload.db.games.len(),
                    "diff": dbupdate::render_diff(&changes),
                }),
                pretty(args),
            )
        }
        "import" => {
            let file = positional(args)
                .get(1)
                .copied()
                .ok_or("db import needs a signed update file")?;
            let payload =
                dbupdate::verify(&std::fs::read_to_string(file)?, dbupdate::PINNED_PUBLIC_KEY_HEX)?;
            let store = DbStore::open(&root_from(args))?;
            let installed = store.state().map(|s| s.installed_version).unwrap_or(0);
            if payload.version <= installed {
                return Err(format!(
                    "update version {} is not above the installed version {installed}",
                    payload.version
                )
                .into());
            }
            let bundled = db()?;
            let changes = dbupdate::diff(&bundled, &payload.db);
            let rendered = dbupdate::render_diff(&changes);
            if has(args, "--activate") {
                let state = store.activate(&payload)?;
                print_json(
                    &serde_json::json!({
                        "activated": true,
                        "state": state,
                        "diff": rendered,
                    }),
                    pretty(args),
                )
            } else {
                print_json(
                    &serde_json::json!({
                        "activated": false,
                        "would_install_version": payload.version,
                        "installed_version": installed,
                        "diff": rendered,
                        "next": "run again with --activate to install this snapshot",
                    }),
                    pretty(args),
                )
            }
        }
        "status" => {
            let store = DbStore::open(&root_from(args))?;
            print_json(
                &serde_json::json!({
                    "state": store.state(),
                    "active_present": store.dir().join("active.json").exists(),
                    "previous_present": store.dir().join("previous.json").exists(),
                    "pinned_key_hex": dbupdate::PINNED_PUBLIC_KEY_HEX,
                }),
                pretty(args),
            )
        }
        other => Err(format!("unknown db subcommand '{other}'").into()),
    }
}

// ---------------------------------------------------------------------------------------------
// Elevated operations
// ---------------------------------------------------------------------------------------------

fn plan_digest_from(args: &[String]) -> Result<String, Box<dyn Error>> {
    let path = flag(args, "--plan").ok_or("this command needs --plan <plan.json>")?;
    let plan: OptimizationPlan = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    Ok(engine::plan_digest(&plan))
}

fn prepare_request(op: BrokerOp, plan_digest: String, root: &Path, pretty: bool) -> Cli {
    let before = broker::read_before(&op)?;
    let doc = RequestDoc::new(op, plan_digest, before);
    broker::validate(&doc).map_err(|e| format!("invalid request: {e}"))?;
    let dir = root.join("broker").join("requests");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}-{}.json", now_unix(), std::process::id()));
    std::fs::write(&path, serde_json::to_string_pretty(&doc)?)?;
    print_json(
        &serde_json::json!({
            "request": path.display().to_string(),
            "digest": doc.digest(),
            "diff": broker::describe(&doc.op, doc.expected_before.as_deref()),
            "next": format!("taxpatch elevate run \"{}\" --approve {}", path.display(), doc.digest()),
        }),
        pretty,
    )
}

fn cmd_elevate(args: &[String]) -> Cli {
    let Some(sub) = positional(args).first().copied() else {
        return Err("elevate needs power, gpu-pref, run, rollback or list".into());
    };
    let root = root_from(args);
    match sub {
        "power" => {
            let scheme = flag(args, "--scheme").ok_or("elevate power needs --scheme <guid>")?;
            let digest = plan_digest_from(args)?;
            prepare_request(
                BrokerOp::PowerSchemeSet { scheme: scheme.to_string() },
                digest,
                &root,
                pretty(args),
            )
        }
        "gpu-pref" => {
            let exe = flag(args, "--exe").ok_or("elevate gpu-pref needs --exe <path>")?;
            let preference = GpuPreference::parse(flag(args, "--preference").unwrap_or("default"))
                .ok_or("preference must be high, power or default")?;
            let digest = plan_digest_from(args)?;
            prepare_request(
                BrokerOp::GraphicsPreferenceSet { exe: exe.to_string(), preference },
                digest,
                &root,
                pretty(args),
            )
        }
        "run" => {
            let file = positional(args)
                .get(1)
                .copied()
                .ok_or("elevate run needs a request file")?;
            let approve = flag(args, "--approve").ok_or("elevate run needs --approve <digest>")?;
            let broker_exe = broker_binary();
            let broker_args = vec![
                "run".to_string(),
                file.to_string(),
                "--approve".to_string(),
                approve.to_string(),
                "--root".to_string(),
                root.display().to_string(),
            ];
            let code = launch_elevated(&broker_exe, &broker_args)?;
            Ok(code)
        }
        "rollback" => {
            let target = if has(args, "--last") {
                "--last".to_string()
            } else {
                positional(args)
                    .get(1)
                    .copied()
                    .ok_or("elevate rollback needs --last or a record id")?
                    .to_string()
            };
            let broker_exe = broker_binary();
            let broker_args = vec![
                "rollback".to_string(),
                target,
                "--root".to_string(),
                root.display().to_string(),
            ];
            let code = launch_elevated(&broker_exe, &broker_args)?;
            Ok(code)
        }
        "list" => {
            let records = broker::BrokerRecord::list(&root.join("broker"));
            print_json(&serde_json::to_value(&records)?, pretty(args))
        }
        other => Err(format!("unknown elevate subcommand '{other}'").into()),
    }
}

fn broker_binary() -> PathBuf {
    let name = if cfg!(windows) { "taxpatch-broker.exe" } else { "taxpatch-broker" };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

#[cfg(windows)]
fn launch_elevated(broker: &Path, args: &[String]) -> Result<i32, String> {
    use std::ffi::c_void;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: isize,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: isize,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: isize,
        dw_hot_key: u32,
        h_icon: isize,
        h_process: isize,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(handle: isize, code: *mut u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    if !broker.exists() {
        return Err(format!("the broker was not found next to this program: {}", broker.display()));
    }
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb = wide("runas");
    let file = wide(&broker.to_string_lossy());
    let parameters: Vec<String> = args
        .iter()
        .map(|a| {
            if a.contains(' ') {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect();
    let parameters = wide(&parameters.join(" "));

    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: 0x0000_0040, // SEE_MASK_NOCLOSEPROCESS
        hwnd: 0,
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: parameters.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: 1,
        h_inst_app: 0,
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: 0,
        dw_hot_key: 0,
        h_icon: 0,
        h_process: 0,
    };
    let launched = unsafe { ShellExecuteExW(&mut info) };
    if launched == 0 || info.h_process == 0 {
        return Err("elevation was cancelled or refused".into());
    }
    unsafe { WaitForSingleObject(info.h_process, 0xFFFF_FFFF) };
    let mut code: u32 = 1;
    unsafe { GetExitCodeProcess(info.h_process, &mut code) };
    unsafe { CloseHandle(info.h_process) };
    Ok(code as i32)
}

#[cfg(not(windows))]
fn launch_elevated(broker: &Path, args: &[String]) -> Result<i32, String> {
    if !broker.exists() {
        return Err(format!("the broker was not found next to this program: {}", broker.display()));
    }
    let status = std::process::Command::new(broker)
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(status.code().unwrap_or(1))
}


// ---------------------------------------------------------------------------------------------
// TaxScale external spatial upscaling
// ---------------------------------------------------------------------------------------------

fn cmd_taxscale(args: &[String]) -> Cli {
    let Some(sub) = positional(args).first().copied() else {
        return Err("taxscale needs 'run'".into());
    };
    if sub != "run" {
        return Err(format!("unknown taxscale subcommand '{sub}'").into());
    }
    let hwnd: i64 = if let Some(value) = flag(args, "--hwnd") {
        value.parse()?
    } else if let Some(title) = flag(args, "--title") {
        taxpatcher_core::upscale::find_window(title)
            .ok_or("no open window has exactly that title")?
    } else {
        return Err("taxscale run needs --hwnd <handle> or --title <exact title>".into());
    };
    let filter = taxpatcher_core::upscale::Filter::parse(flag(args, "--filter").unwrap_or("sharp"))
        .ok_or("--filter must be basic or sharp")?;
    let seconds: u32 = flag(args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(120);
    let output = match flag(args, "--output") {
        Some(spec) => {
            let (w, h) = spec.split_once('x').ok_or("--output must be WIDTHxHEIGHT")?;
            Some((w.parse::<u32>()?, h.parse::<u32>()?))
        }
        None => None,
    };

    // TaxShield still applies: capture must be permitted for a named game's record.
    if let Some(game_id) = flag(args, "--game") {
        let database = db()?;
        if let Some(record) = database.find(game_id) {
            policy::review(Request {
                record,
                build: flag(args, "--build").unwrap_or("unknown"),
                operation: Operation::StartCapture,
                approved: true,
            })?;
        }
    }

    let report = taxpatcher_core::upscale::run(hwnd, output, filter, seconds)?;
    print_json(&report, pretty(args))
}
