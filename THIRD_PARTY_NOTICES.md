# Third-party notices

TaxPatcher itself is licensed under Apache-2.0 (`LICENSE`).

## Runtime dependencies

| Component | Version | License | Use | Redistributed |
| --- | --- | --- | --- | --- |
| `serde` | 1.0 | MIT OR Apache-2.0 | Structured data (de)serialisation | Yes, compiled in |
| `serde_json` | 1.0 | MIT OR Apache-2.0 | JSON documents, canonical digests | Yes, compiled in |
| `sha2` | 0.10 | MIT OR Apache-2.0 | SHA-256 digests for backups and packages | Yes, compiled in |
| `thiserror` | 2.0 | MIT OR Apache-2.0 | Error types | Yes, compiled in |
| .NET / WPF | 10.0 | MIT (runtime under Microsoft's redistribution terms) | Desktop interface | Yes, self-contained publish |
| SQLite | 3.x | Public domain | Planned local store; not yet linked | Not yet |

## Tools used at build time only

| Tool | License | Notes |
| --- | --- | --- |
| Rust toolchain | MIT OR Apache-2.0 | Build only |
| NSIS | zlib/libpng | Installer; its own license applies to the installer stub |
| GitHub Actions runners | GitHub terms | CI only |

## Evaluated, not yet incorporated

| Component | License (verify at the pinned source) | Intended use |
| --- | --- | --- |
| AMD FidelityFX Super Resolution 1 | MIT (per upstream repository) | Candidate for TaxScale FSR after exact-source review |
| Intel PresentMon | MIT (per upstream repository) | Reference for permitted ETW measurement components; not a runtime dependency |

Before any of these is bundled, the exact pinned version, its transitive components, its
redistribution terms and its attribution text must be recorded here, and the notice must ship in
the installer.

No game assets, game binaries, model weights or vendor drivers are redistributed by TaxPatcher.
