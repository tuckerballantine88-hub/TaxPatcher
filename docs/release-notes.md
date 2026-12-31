# TaxPatcher release notes

## v1.0.0 — Genesis (source release; stable artifact pending verification)

### Implemented in this source tree

- **Core engine (Rust)**: hardware profile model, bottleneck assessment, deterministic plan
  generation for six presets, quality-recovery proposals.
- **TaxShield**: deny-by-default operation policy — unknown mechanisms, unknown keys, out-of-domain
  values, unverified builds and unapproved changes are refused. No bypass exists.
- **TaxVault / TaxRecovery**: transaction journals, verified backups, durable writes, readback
  verification, and restoration that refuses to overwrite files changed after application.
- **TaxScan**: Windows detection of CPU, memory, power source, display extent and DXGI adapters with
  per-interface provenance; unknown values stay unknown.
- **TaxLibrary**: Steam and Epic manifest discovery, plus manual selection.
- **TaxScore**: bundled, versioned compatibility database; classifications are capability
  statements, not performance claims.
- **TaxPackage**: `.taxpatch` v1 — single bounded JSON document, canonical digest, strict schema,
  no executable content, validated against the installed database on import.
- **TaxBench**: frame-time statistics (average, 1% and 0.1% lows, p99, severe spikes), stability gate,
  and comparison that refuses non-comparable or non-measured runs. PresentMon CSV import.
- **Desktop interface**: WPF shell with the eight destinations, original branding and palette,
  keyboard shortcuts, reduced-motion support, and views wired to the core rather than mocked.
- **Installer**: offline NSIS script with shortcuts, `.taxpatch` association, optional startup,
  restore-then-uninstall flow and retention choice.

### Not implemented yet

External capture, upscaling and frame generation; the elevated operation broker; live ETW
benchmarking; background component and tray; automatic power profiles; overlay; TaxLab research
items; signed compatibility updates; code signing. See `docs/known-limitations.md`.

### Verification status

No benchmark result, hardware test or game compatibility verification is included in this release,
because none has been performed. The bundled database contains no verified adapters, so every real
title is classified `Generic` or `Restricted`. This release is published as source and as a
CI-built artifact; it is not a claim of measured performance.

### Installing

Run `TaxPatcher_Setup.exe`. Verify it against `SHA256SUMS.txt`. If no code-signing certificate is
attached, Windows may warn about an unsigned binary — verify the checksum instead of bypassing the
warning.
