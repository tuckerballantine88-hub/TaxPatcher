//! Background agent logic that does not depend on Windows: what to watch, how a launched
//! process maps to a known game, the startup entry, and the idle-budget report.
//!
//! The agent only *notifies*. It never applies a saved patch when a game launches: applying is
//! always an explicit action in the main application.

use crate::games::Discovery;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub game_id: String,
    pub title: String,
    pub install_dir: String,
}

/// Watches for every discovered game that has an installation directory.
pub fn watches_from(discovery: &Discovery) -> Vec<Watch> {
    discovery
        .games
        .iter()
        .filter_map(|game| {
            let install_dir = game.install_dir.clone()?;
            Some(Watch {
                game_id: game.slug.clone(),
                title: game.title.clone(),
                install_dir,
            })
        })
        .collect()
}

fn normalise(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

/// True when `image` lies inside `install_dir`, on a path boundary (`C:\Games\Foo` does not
/// contain `C:\Games\Foobar`).
pub fn path_inside(image: &str, install_dir: &str) -> bool {
    let image = normalise(image);
    let dir = normalise(install_dir);
    if dir.is_empty() || image.is_empty() {
        return false;
    }
    image == dir || image.starts_with(&format!("{dir}\\"))
}

/// The first watch whose directory contains the process image and which has not been reported
/// yet. Matching is a notification aid, not proof: the caller reports it as a suggestion.
pub fn match_launched<'a>(watches: &'a [Watch], image: &str, already_reported: &[String]) -> Option<&'a Watch> {
    watches
        .iter()
        .find(|w| path_inside(image, &w.install_dir) && !already_reported.iter().any(|id| id == &w.game_id))
}

/// Command line written to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
/// Quoted so a path with spaces starts the program it names and nothing else.
pub fn startup_command(binary: &str) -> String {
    format!("\"{}\" --background", binary.replace('"', ""))
}

/// Extracts the program path from a Run value, if it is one TaxPatcher wrote.
pub fn parse_startup_command(value: &str) -> Option<String> {
    let value = value.trim();
    if !value.starts_with('"') {
        return None;
    }
    let end = value[1..].find('"')?;
    let program = &value[1..1 + end];
    if program.to_ascii_lowercase().ends_with("taxpatcher-agent.exe") {
        Some(program.to_string())
    } else {
        None
    }
}

/// Measured cost of the idle agent, as reported by its own `--report` command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdleBudget {
    pub working_set_kb: u64,
    pub cpu_time_ms: u64,
    pub uptime_s: u64,
    pub poll_interval_s: u32,
    pub note: String,
}

impl IdleBudget {
    pub fn render(&self) -> String {
        format!(
            "working set {} KB · CPU {:.2} s total · uptime {} s · poll {} s",
            self.working_set_kb,
            self.cpu_time_ms as f64 / 1000.0,
            self.uptime_s,
            self.poll_interval_s
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(id: &str, dir: &str) -> Watch {
        Watch {
            game_id: id.into(),
            title: id.to_uppercase(),
            install_dir: dir.into(),
        }
    }

    #[test]
    fn a_path_matches_only_on_a_directory_boundary() {
        assert!(path_inside("C:\\Games\\Foobar\\game.exe", "C:\\Games\\Foobar"));
        assert!(path_inside("d:/games/foo/bin/x64/game.exe", "D:\\Games\\Foo"));
        assert!(!path_inside("C:\\Games\\Foobar\\game.exe", "C:\\Games\\Foo"));
        assert!(!path_inside("C:\\Games\\Foo\\game.exe", ""));
    }

    #[test]
    fn a_game_is_reported_once() {
        let watches = vec![watch("foo", "C:\\Games\\Foo"), watch("bar", "C:\\Games\\Bar")];
        let found = match_launched(&watches, "C:\\Games\\Foo\\game.exe", &[]).unwrap();
        assert_eq!(found.game_id, "foo");
        assert!(match_launched(&watches, "C:\\Games\\Foo\\game.exe", &["foo".into()]).is_none());
        assert_eq!(
            match_launched(&watches, "C:\\Games\\Bar\\game.exe", &["foo".into()])
                .unwrap()
                .game_id,
            "bar"
        );
    }

    #[test]
    fn startup_command_is_quoted_and_recognised() {
        let cmd = startup_command("C:\\Program Files\\TaxPatcher\\taxpatcher-agent.exe");
        assert_eq!(
            cmd,
            "\"C:\\Program Files\\TaxPatcher\\taxpatcher-agent.exe\" --background"
        );
        assert_eq!(
            parse_startup_command(&cmd).as_deref(),
            Some("C:\\Program Files\\TaxPatcher\\taxpatcher-agent.exe")
        );
        assert!(parse_startup_command("\"C:\\Other\\tool.exe\" --x").is_none());
    }

    #[test]
    fn budget_renders_measured_values() {
        let budget = IdleBudget {
            working_set_kb: 4200,
            cpu_time_ms: 120,
            uptime_s: 600,
            poll_interval_s: 10,
            note: "measured".into(),
        };
        let line = budget.render();
        assert!(line.contains("4200 KB"));
        assert!(line.contains("poll 10 s"));
    }
}
