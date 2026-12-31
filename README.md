# TaxPatcher

**Built for the hardware you have.** · **Less graphics. More game.**

TaxPatcher is a free, open-source, completely offline Windows application that adapts
supported game graphics settings, driver-level options and Windows configuration to the
capabilities of the computer it is running on — then measures the result and keeps only what
is verified to help.

It is not a game booster, a cheat engine, an injector or an executable patcher. Every change it
makes is a declarative, reversible configuration change, recorded in a transaction journal
with a verified backup taken first.

```
Apache-2.0 · Windows 10/11 · x64 (ARM64 target defined) · No accounts · No telemetry · No network access
```

## What it actually does

| Stage | Component | Behaviour |
| --- | --- | --- |
| Detect | **TaxScan** | CPU, GPU, VRAM, RAM, display, power source and device class, each with provenance |
| Discover | **TaxLibrary** | Installed games from supported storefronts, plus manual selection |
| Classify | **TaxScore** | Compatibility rating from verified evidence only — never inferred from a title |
| Propose | **TaxCore / TaxPort** | Bottleneck assessment and a setting-by-setting plan with reasons |
| Validate | **TaxShield** | Deny-by-default policy check on every operation, including imported packages |
| Approve | **TaxPatcher UI** | Every change is shown before application; nothing is applied silently |
| Protect | **TaxVault / TaxRecovery** | Verified backup, transaction journal, conflict-aware restoration |
| Apply | **TaxEngine** | Typed edits to documented, user-editable configuration only |
| Measure | **TaxBench** | Frame-time statistics with explicit measurement provenance |
| Refine | **TaxBalance / TaxMemory** | Quality recovery and local, evidence-based learning |

## Security philosophy

TaxPatcher never:

- injects, hooks or patches executables, or reads or writes game memory;
- bypasses, disables or conceals anything from anti-cheat, DRM or security software;
- overclocks, changes voltages, or modifies firmware or drivers;
- writes undocumented registry keys or disables Windows security features;
- executes imported content, and never connects to a network.

Restricted or unverified games fall back to verified general optimization only. **No
third-party gaming utility can guarantee zero anti-cheat account risk**, and TaxPatcher does
not claim to.

The full boundary is documented in [SECURITY.md](SECURITY.md). The mechanism that enforces it
is `src/policy.rs`.

## Repository layout

```
src/            Rust core: model, policy, compatibility, engine, vault, benchmark, scanner
src/bin/        taxpatch — headless CLI harness (JSON in/out, used by the UI and by tests)
desktop/        WPF desktop application (C# .NET 10, TaxPatcher.Desktop)
tests/          Integration tests over the real pipeline (fixtures, no live games)
compatibility/  Bundled offline compatibility database (versioned JSON)
assets/         Original branding: SVG master, icon pipeline, palette
installer/      NSIS 3 installer producing TaxPatcher_Setup.exe
docs/           Architecture, threat model, compatibility, benchmark method, limitations
experimental/   TaxLab: isolated research, disabled by default
.github/        CI: build, test, policy validation, packaging, release
```

## Building

Requirements: Rust 1.82+ (MSVC toolchain), Windows SDK 10.0.22621+, .NET 10 SDK, NSIS 3.

```powershell
# core + CLI + tests
cargo test --workspace
cargo build --release

# desktop application
dotnet build desktop/TaxPatcher.Desktop/TaxPatcher.Desktop.csproj -c Release

# installer (expects release binaries in installer/staging)
makensis installer/TaxPatcher.nsi
```

`taxpatch` is the reference harness. It is what the desktop application calls, and it is how
the engine is tested without a UI:

```powershell
taxpatch scan --pretty
taxpatch games
taxpatch compat cyberpunk-2077 --build 2.2
taxpatch plan cyberpunk-2077 --preset balanced --target 60
taxpatch plan cyberpunk-2077 --preset balanced --target 60 --approve --write
taxpatch bench summarise --frames frames.json --target 60
taxpatch vault list
taxpatch vault restore --tx <id>
taxpatch patch validate profile.taxpatch
```

## Verification status

This repository is engineered to be built and verified by CI and by real hardware, and the
project records exactly what has been proven. Nothing in this README is a benchmark claim.

| Claim | Status |
| --- | --- |
| Core logic unit/integration tested | Covered by `cargo test`; run in CI on `windows-latest` |
| Windows API detection | Implemented; requires on-device validation (see `docs/known-limitations.md`) |
| Benchmark numbers | None published — no measured results are fabricated anywhere in this repo |
| Game compatibility | Bundled records are unverified structure, not tested support claims |
| Hardware matrix | Defined in `docs/testing.md`; results published as they are obtained |
| Offline operation | Design constraint, verified by `tests/offline.rs` and network-free process audit |

## License

Apache License 2.0. Third-party attributions in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
