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
- NSIS installer script, CI and release workflows, documentation set.

Known gaps are listed in `docs/known-limitations.md`. No benchmark, hardware test or game
compatibility verification was performed for this release.
