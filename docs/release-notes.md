# TaxPatcher release notes

## v1.0.0 — Genesis

### What is in this release

- **Core engine (Rust)**: hardware profile model, bottleneck assessment, deterministic plan
  generation for six presets, quality-recovery proposals.
- **TaxShield**: deny-by-default operation policy — unknown mechanisms, unknown keys, out-of-domain
  values, unverified builds and unapproved changes are refused. No bypass exists.
- **TaxVault / TaxRecovery**: transaction journals, verified backups, durable writes, readback
  verification, and restoration that refuses to overwrite files changed after application.
- **TaxScan / TaxLibrary / TaxScore**: Windows detection with per-interface provenance, Steam and
  Epic manifest discovery, and a bundled offline compatibility database whose classifications are
  capability statements, not performance claims.
- **TaxPackage**: `.taxpatch` v1 — bounded JSON, canonical digest, strict schema, no executable
  content, validated against the installed database on import.
- **TaxBench**: frame-time statistics and stability gate; PresentMon CSV import; **live capture**
  through a real-time ETW session on the DXGI/D3D9 Present events of one process, recorded with
  `Measured` provenance.
- **TaxScale Basic and Sharp**: external spatial upscaling of a selected window —
  Windows.Graphics.Capture into Direct3D 11, precompiled bilinear/bicubic and contrast-adaptive
  sharpen shaders compiled by `build.rs`, DXGI flip-model presentation in a non-activating window,
  refusal paths and a measured overhead report. No injection.
- **Elevated operation broker** (`taxpatch-broker`): two enumerated operations only — Windows power
  scheme selection and the documented per-application graphics preference — with approval digest,
  state re-validation before acting, and rollback records.
- **Background agent** (`taxpatcher-agent`): tray menu, optional per-user startup entry, launch
  detection from install paths (notification only; nothing is ever applied automatically), battery
  and AC state, and a measured idle-budget report.
- **Signed offline database updates**: Ed25519 over a pinned key, schema and version floor,
  mechanism check against installed adapters, record diff, staged activation keeping the previous
  snapshot.
- **Desktop interface**: WPF shell with the eight destinations, original branding and palette,
  keyboard shortcuts, reduced-motion support, live benchmark controls and the database import
  screen, wired to the core rather than mocked.
- **Installer**: offline NSIS script with shortcuts, `.taxpatch` association, optional startup,
  restore-then-uninstall flow and retention choice.

### Not built in this release

Frame generation (TaxFrame), the optional performance overlay, automatic battery/plugged-in power
profile switching, driver-level upscaling/graphics settings, and the TaxLab research items. Code
signing is not available, so the installer is unsigned.

### Verification status

Every automated check runs in CI on Linux and Windows: unit and integration tests, the harness
self-check, database validation, the WPF build and the installer build. No benchmark result,
hardware test or game compatibility verification is included, because no physical test machine or
game was available: the bundled database contains no verified adapters, so every real title is
classified `Generic` or `Restricted`. The Windows-only mechanisms (ETW capture, broker, agent,
upscaling) are compiled and their pure logic is tested, but they have not been run on Windows
hardware. The pinned database-update key is a development key (RFC 8032 test vector 1); generate a
release key with `taxpatch db keygen` before distributing signed updates. See
`docs/known-limitations.md`.

### Installing

Run `TaxPatcher_Setup.exe`. Verify it against `SHA256SUMS.txt`. Because no code-signing certificate
is attached, Windows may warn about an unsigned binary — verify the checksum rather than bypassing
the warning.
