# Changelog

## 1.0.0 — Genesis

Initial source release.

- Core Rust workspace: `model`, `compat`, `policy`, `engine`, `ini`, `vault`, `patch`, `bench`,
  `scan`, `games`, plus the `taxpatch` reference harness.
- WPF desktop shell with the eight primary destinations, keyboard shortcuts (Ctrl+1…8), reduced
  motion and palette/branding.
- Windows detection provider (CPU, memory, power, display extent, DXGI adapters) with explicit
  provenance and unknowns.
- Steam and Epic manifest discovery.
- Bundled offline compatibility database with per-record permissions and no unverified claims.
- `.taxpatch` v1 package format with canonical digest and strict validation.
- Transaction journals, verified backups and conflict-aware restoration.
- Frame-time statistics, stability gate and comparison with provenance enforcement.
- Frame-time statistics, stability gate and comparison with provenance enforcement.
- Live capture: real-time ETW consumer for DXGI/D3D9 Present events of one process, with a
  progress/stop file protocol and a `bench live` command that records measured runs.
- Elevated operation broker (`taxpatch-broker`, `taxpatch elevate`): enumerated operations only
  (power scheme, per-application graphics preference), approval digest, re-validation before
  acting and rollback records.
- Background agent (`taxpatcher-agent`): tray menu, optional per-user startup entry, launch
  detection from install paths, power state and a measured idle-budget report.
- Signed offline compatibility-database updates: Ed25519 signature over a pinned key, schema and
  version floor, mechanism check against installed adapters, record diff and staged activation
  that keeps the previous snapshot.
- TaxScale external spatial upscaling: Windows.Graphics.Capture, Direct3D 11, embedded
  fxc-compiled bilinear/bicubic and contrast-adaptive sharpen shaders, DXGI flip-model
  presentation in a non-activating window, refusal paths and a measured overhead report.
- NSIS installer script, CI and release workflows, documentation set.

Known gaps are listed in `docs/known-limitations.md`. No benchmark, hardware test or game
compatibility verification was performed for this release, and the Windows-only paths (ETW,
broker, agent, upscaling) have been compiled but not run on Windows hardware.
