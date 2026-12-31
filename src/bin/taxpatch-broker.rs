//! `taxpatch-broker` — the elevated entry point.
//!
//! It accepts exactly one enumerated operation per invocation from a request document, refuses
//! anything that does not match the approval digest, shows the exact privileged diff in its own
//! console window, re-reads the current state immediately before acting, applies the operation,
//! records a rollback entry and exits. It accepts no scripts, paths or commands beyond the
//! bounded values validated by [`taxpatcher_core::broker`].

use std::error::Error;
use std::io::Write;
use std::path::PathBuf;

use taxpatcher_core::broker::{self, BrokerOp, BrokerRecord, RequestDoc};
use taxpatcher_core::model::now_unix;

type Cli = Result<i32, Box<dyn Error>>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match dispatch(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("taxpatch-broker: {e}");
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
        "run" => cmd_run(&args[1..]),
        "rollback" => cmd_rollback(&args[1..]),
        "list" => cmd_list(&args[1..]),
        _ => {
            print_help();
            Ok(2)
        }
    }
}

fn print_help() {
    println!("taxpatch-broker — elevated TaxPatcher operations");
    println!("  run <request.json> --approve <digest> [--yes] [--root <data dir>]");
    println!("  rollback (--last | <record id>) [--root <data dir>]");
    println!("  list [--root <data dir>]");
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

fn root_from(args: &[String]) -> PathBuf {
    if let Some(v) = flag(args, "--root") {
        return PathBuf::from(v);
    }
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

fn broker_dir(args: &[String]) -> PathBuf {
    root_from(args).join("broker")
}

fn cmd_run(args: &[String]) -> Cli {
    let file = positional(args)
        .first()
        .copied()
        .ok_or("run needs a request document")?;
    let approve = flag(args, "--approve").ok_or("run needs --approve <digest>")?;
    let text = std::fs::read_to_string(file)?;
    let doc: RequestDoc = serde_json::from_str(&text)?;
    broker::validate(&doc).map_err(|e| format!("request rejected before acting: {e}"))?;

    let digest = doc.digest();
    if !digest.eq_ignore_ascii_case(approve) {
        eprintln!("Approval digest does not match this request.");
        eprintln!("  approved: {approve}");
        eprintln!("  computed: {digest}");
        return Ok(3);
    }

    println!("TaxPatcher — privileged operation");
    println!("  operation   : {}", doc.op.label());
    println!("  plan digest : {}", doc.plan_digest);
    println!("  approved as : {digest}");
    println!();
    println!("Exact privileged diff:");
    println!("  {}", broker::describe(&doc.op, doc.expected_before.as_deref()));
    println!();

    if !has(args, "--yes") {
        print!("Type APPLY to perform this change: ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        if line.trim() != "APPLY" {
            println!("Cancelled; nothing was changed.");
            return Ok(4);
        }
    }

    // Re-validate immediately before acting: the core re-reads the current state and refuses if
    // it differs from what the request recorded.
    let (before, after) = match broker::apply(&doc.op, doc.expected_before.as_deref()) {
        Ok(result) => result,
        Err(e) => {
            eprintln!("Operation refused: {e}");
            return Ok(5);
        }
    };

    let record = BrokerRecord {
        id: format!("{}-{}", now_unix(), std::process::id()),
        created_unix: now_unix(),
        plan_digest: doc.plan_digest.clone(),
        op: doc.op.clone(),
        before,
        after: after.clone(),
        rolled_back: false,
    };
    let dir = broker_dir(args);
    if let Err(e) = record.save(&dir) {
        eprintln!("Applied, but the rollback record could not be written: {e}");
        return Ok(6);
    }
    println!("Applied: {}", broker::describe(&doc.op, record.before.as_deref()));
    println!("Rollback record: {}/{}", dir.display(), record.id);
    Ok(0)
}

fn cmd_rollback(args: &[String]) -> Cli {
    let dir = broker_dir(args);
    let records = BrokerRecord::list(&dir);
    let target: Option<BrokerRecord> = if has(args, "--last") {
        records.iter().rev().find(|r| !r.rolled_back).cloned()
    } else {
        let id = positional(args)
            .first()
            .copied()
            .ok_or("rollback needs a record id or --last")?;
        records.iter().find(|r| r.id == id).cloned()
    };
    let Some(mut record) = target else {
        eprintln!("No matching rollback record.");
        return Ok(3);
    };
    broker::rollback(&record).map_err(|e| format!("rollback failed: {e}"))?;
    record.rolled_back = true;
    record.save(&dir).map_err(|e| format!("rollback applied but not recorded: {e}"))?;
    println!("Rolled back {} ({})", record.id, record.op.label());
    Ok(0)
}

fn cmd_list(args: &[String]) -> Cli {
    let records = BrokerRecord::list(&broker_dir(args));
    println!("{}", serde_json::to_string_pretty(&records.iter().map(|r| {
        serde_json::json!({
            "id": r.id,
            "operation": r.op.label(),
            "before": r.before,
            "after": r.after,
            "rolled_back": r.rolled_back,
        })
    }).collect::<Vec<_>>())?);
    Ok(0)
}

/// Used by the agent binary as well: a small helper so both binaries print operation labels the
/// same way.
#[allow(dead_code)]
fn operation_label(op: &BrokerOp) -> &'static str {
    op.label()
}
