//! TaxLibrary discovery: installed games from supported storefronts.
//!
//! Discovery is read-only. Launchers are never executed, no credentials are requested and no
//! launcher service is contacted: only their local, plain-text manifests are parsed. Every
//! discovered entry keeps the path of the manifest it came from so the user can audit it.
//!
//! Implemented: Steam, Epic Games Store. Other storefronts and manual selection are reported
//! honestly as unsupported by this module (see `docs/known-limitations.md`).

use crate::compat::CompatDb;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Storefront {
    Steam,
    Epic,
    Gog,
    EaApp,
    Ubisoft,
    BattleNet,
    Xbox,
    Manual,
    Other,
}

impl Storefront {
    pub fn id(self) -> &'static str {
        match self {
            Storefront::Steam => "steam",
            Storefront::Epic => "epic",
            Storefront::Gog => "gog",
            Storefront::EaApp => "ea_app",
            Storefront::Ubisoft => "ubisoft",
            Storefront::BattleNet => "battlenet",
            Storefront::Xbox => "xbox",
            Storefront::Manual => "manual",
            Storefront::Other => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InstalledGame {
    /// Store-local identifier (Steam appid, Epic catalog item id, …).
    pub local_id: String,
    pub title: String,
    pub store: Storefront,
    /// Slug derived from the title, used to match a compatibility record.
    pub slug: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_dir: Option<String>,
    /// Build identifier as the manifest states it, or `unknown`.
    pub build: String,
    pub manifest: String,
    /// Identifier of the matching compatibility record, if the installed database knows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compat_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Discovery {
    pub games: Vec<InstalledGame>,
    pub sources: Vec<String>,
    pub warnings: Vec<String>,
}

/// A slug used for matching: lower-case, `[a-z0-9]` runs joined by single dashes.
pub fn slugify(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut last_dash = true;
    for c in title.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SteamManifest {
    pub appid: String,
    pub name: String,
    pub build_id: Option<String>,
    pub install_dir: Option<String>,
}

/// Parses the flat key/value structure of an `appmanifest_*.acf` file.
///
/// The format is a nested VDF document, but the fields TaxPatcher needs live at the top level of
/// `AppState`, so a line-oriented reader is sufficient and avoids a general parser for untrusted
/// input.
pub fn parse_steam_manifest(text: &str) -> Option<SteamManifest> {
    if text.len() > 1024 * 1024 {
        return None;
    }
    let mut manifest = SteamManifest::default();
    let mut depth = 0i32;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('{') {
            depth += 1;
            continue;
        }
        if line.starts_with('}') {
            depth -= 1;
            continue;
        }
        // Only fields directly inside `AppState` (depth 1) are meaningful; nested blocks such as
        // `UserConfig` are not part of the graphics configuration.
        if depth != 1 {
            continue;
        }
        let mut parts = line.split('"').filter(|s| !s.trim().is_empty());
        let key = parts.next().unwrap_or("").trim();
        let value = parts.next().unwrap_or("").trim();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        match key.to_ascii_lowercase().as_str() {
            "appid" => manifest.appid = value.to_string(),
            "name" => manifest.name = value.to_string(),
            "buildid" => manifest.build_id = Some(value.to_string()),
            "installdir" => manifest.install_dir = Some(value.to_string()),
            _ => {}
        }
    }
    if manifest.name.is_empty() {
        None
    } else {
        Some(manifest)
    }
}

/// Extra library roots declared in `libraryfolders.vdf`, as absolute paths.
pub fn parse_steam_library_folders(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if text.len() > 1024 * 1024 {
        return out;
    }
    for raw in text.lines() {
        let line = raw.trim();
        if !line.contains("\"path\"") {
            continue;
        }
        let mut parts = line.split('"').filter(|s| !s.trim().is_empty());
        let _key = parts.next();
        if let Some(value) = parts.next() {
            let path = value.trim().replace("\\\\", "\\");
            if !path.is_empty() && path.len() < 260 {
                out.push(PathBuf::from(path));
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EpicManifest {
    pub display_name: String,
    pub app_name: String,
    pub build_version: Option<String>,
    pub install_location: Option<String>,
}

/// Parses an Epic launcher `.item` manifest (a JSON document with string fields).
pub fn parse_epic_manifest(text: &str) -> Option<EpicManifest> {
    if text.len() > 4 * 1024 * 1024 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let get = |k: &str| value.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
    let display_name = get("DisplayName").unwrap_or_default();
    if display_name.is_empty() {
        return None;
    }
    Some(EpicManifest {
        display_name,
        app_name: get("AppName").unwrap_or_default(),
        build_version: get("BuildVersion"),
        install_location: get("InstallLocation"),
    })
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from)
}

/// Candidate Steam roots, from the environment only.
fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = env_path(var) {
            roots.push(base.join("Steam"));
        }
    }
    if let Some(local) = env_path("LOCALAPPDATA") {
        roots.push(local.join("Programs").join("Steam"));
    }
    let mut seen = Vec::new();
    roots.retain(|p| {
        let keep = p.is_dir() && !seen.iter().any(|s: &PathBuf| s == p);
        if keep {
            seen.push(p.clone());
        }
        keep
    });
    roots
}

fn discover_steam(games: &mut Vec<InstalledGame>, sources: &mut Vec<String>, warnings: &mut Vec<String>) {
    for root in steam_roots() {
        let steamapps = root.join("steamapps");
        if !steamapps.is_dir() {
            continue;
        }
        sources.push(format!("Steam: {}", steamapps.display()));
        if let Ok(text) = std::fs::read_to_string(steamapps.join("libraryfolders.vdf")) {
            for extra in parse_steam_library_folders(&text) {
                let apps = extra.join("steamapps");
                if apps.is_dir() {
                    sources.push(format!("Steam library: {}", apps.display()));
                    read_appmanifests(&apps, games, warnings);
                }
            }
        }
        read_appmanifests(&steamapps, games, warnings);
    }
}

fn read_appmanifests(dir: &Path, games: &mut Vec<InstalledGame>, warnings: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        warnings.push(format!("could not read {}", dir.display()));
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            warnings.push(format!("could not read {}", entry.path().display()));
            continue;
        };
        let Some(manifest) = parse_steam_manifest(&text) else {
            warnings.push(format!("{} is not a recognisable Steam manifest", entry.path().display()));
            continue;
        };
        games.push(InstalledGame {
            local_id: manifest.appid,
            slug: slugify(&manifest.name),
            title: manifest.name,
            store: Storefront::Steam,
            install_dir: manifest.install_dir,
            build: manifest.build_id.unwrap_or_else(|| "unknown".into()),
            manifest: entry.path().display().to_string(),
            compat_id: None,
        });
    }
}

fn discover_epic(games: &mut Vec<InstalledGame>, sources: &mut Vec<String>, warnings: &mut Vec<String>) {
    let Some(program_data) = env_path("ProgramData") else {
        return;
    };
    let manifests = program_data
        .join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests");
    if !manifests.is_dir() {
        return;
    }
    sources.push(format!("Epic Games Store: {}", manifests.display()));
    let Ok(entries) = std::fs::read_dir(&manifests) else {
        warnings.push(format!("could not read {}", manifests.display()));
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            warnings.push(format!("could not read {}", path.display()));
            continue;
        };
        let Some(manifest) = parse_epic_manifest(&text) else {
            continue;
        };
        games.push(InstalledGame {
            local_id: manifest.app_name.clone(),
            slug: slugify(&manifest.display_name),
            title: manifest.display_name,
            store: Storefront::Epic,
            install_dir: manifest.install_location,
            build: manifest.build_version.unwrap_or_else(|| "unknown".into()),
            manifest: path.display().to_string(),
            compat_id: None,
        });
    }
}

/// Resolves each discovered game against the bundled database by slug or exact title.
fn attach_records(games: &mut [InstalledGame], db: &CompatDb) {
    for game in games.iter_mut() {
        let found = db
            .games
            .iter()
            .find(|r| r.id.eq_ignore_ascii_case(&game.slug) || slugify(&r.title) == game.slug);
        if let Some(record) = found {
            game.compat_id = Some(record.id.clone());
        }
    }
}

/// Runs every storefront adapter that is implemented.
pub fn discover(db: Option<&CompatDb>) -> Discovery {
    let mut games = Vec::new();
    let mut sources = Vec::new();
    let mut warnings = Vec::new();

    discover_steam(&mut games, &mut sources, &mut warnings);
    discover_epic(&mut games, &mut sources, &mut warnings);

    if let Some(db) = db {
        attach_records(&mut games, db);
    }
    games.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));

    warnings.push(
        "GOG, EA App, Ubisoft Connect, Battle.net and Xbox discovery are not implemented; use manual selection for these titles"
            .into(),
    );

    Discovery { games, sources, warnings }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACF: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"1091500\"\n\t\"name\"\t\t\"Cyberpunk 2077\"\n\t\"installdir\"\t\t\"Cyberpunk 2077\"\n\t\"buildid\"\t\t\"12345678\"\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n}\n";

    #[test]
    fn steam_manifest_fields_are_read() {
        let m = parse_steam_manifest(ACF).unwrap();
        assert_eq!(m.appid, "1091500");
        assert_eq!(m.name, "Cyberpunk 2077");
        assert_eq!(m.build_id.as_deref(), Some("12345678"));
        assert_eq!(m.install_dir.as_deref(), Some("Cyberpunk 2077"));
    }

    #[test]
    fn steam_manifest_without_a_name_is_ignored() {
        assert!(parse_steam_manifest("\"AppState\"\n{\n}\n").is_none());
    }

    #[test]
    fn library_folders_are_extracted() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\\\\Steam\"\n\t}\n}\n";
        let paths = parse_steam_library_folders(vdf);
        assert_eq!(paths.len(), 2);
        assert!(paths[1].to_string_lossy().contains("Games"));
    }

    #[test]
    fn epic_manifest_fields_are_read() {
        let item = r#"{"DisplayName":"Fortnite","AppName":"Fortnite","BuildVersion":"1.2.3","InstallLocation":"C:\\Games\\Fortnite"}"#;
        let m = parse_epic_manifest(item).unwrap();
        assert_eq!(m.display_name, "Fortnite");
        assert_eq!(m.build_version.as_deref(), Some("1.2.3"));
    }

    #[test]
    fn malformed_epic_manifest_is_ignored() {
        assert!(parse_epic_manifest("{").is_none());
    }

    #[test]
    fn slugs_are_stable() {
        assert_eq!(slugify("Cyberpunk 2077"), "cyberpunk-2077");
        assert_eq!(slugify("EA SPORTS FC 25"), "ea-sports-fc-25");
        assert_eq!(slugify("  --Hollow Knight--  "), "hollow-knight");
    }

    #[test]
    fn oversized_manifests_are_refused() {
        let big = "x".repeat(1024 * 1024 + 1);
        assert!(parse_steam_manifest(&big).is_none());
    }
}
