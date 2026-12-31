//! Build script: compiles the TaxScale HLSL shaders to DXBC at build time on Windows, so the
//! binary embeds precompiled bytecode rather than compiling shaders when a session starts.
//!
//! On other targets there is nothing to compile: the upscaler is Windows-only.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=shaders/upscale.hlsl");
    println!("cargo:rerun-if-env-changed=FXC");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let fxc = match find_fxc() {
        Some(path) => path,
        None => panic!(
            "fxc.exe was not found. Install the Windows SDK, or set FXC to the full path of fxc.exe "
        ),
    };

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let targets = [
        ("VSMain", "vs_5_0", "upscale_vs.cso"),
        ("PSBasic", "ps_5_0", "upscale_basic.cso"),
        ("PSBicubic", "ps_5_0", "upscale_bicubic.cso"),
        ("PSSharp", "ps_5_0", "upscale_sharp.cso"),
    ];

    for (entry, profile, output) in targets {
        let destination = out_dir.join(output);
        let status = Command::new(&fxc)
            .args([
                "/nologo",
                "/O3",
                "/T",
                profile,
                "/E",
                entry,
                "/Fo",
                destination.to_str().expect("output path is valid UTF-8"),
                "shaders/upscale.hlsl",
            ])
            .status()
            .unwrap_or_else(|e| panic!("could not run fxc ({}): {e}", fxc.display()));
        if !status.success() {
            panic!("fxc failed to compile {entry} ({profile})");
        }
    }
}

fn find_fxc() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("FXC") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }

    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&kits)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for version in versions {
        for arch in ["x64", "x86", "arm64"] {
            let candidate = version.join(arch).join("fxc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
