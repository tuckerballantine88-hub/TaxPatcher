# Known limitations

This file is the honest counterpart to the README. Items here are not marketing: they record what
this build does not do, and anything here that would block a stable release is marked as such.

## Blocking a stable Genesis release

| # | Limitation | Status |
| --- | --- | --- |
| B1 | No Windows portable executable has been produced in this workspace. The Rust core and WPF project are source-complete for what they contain, but compilation and runtime behaviour on Windows have not been executed here. | CI builds it on `windows-latest`; a human must still confirm the artifact |
| B2 | No game has been measured. The bundled database deliberately contains no verified adapters, so every real title is `Generic` or `Restricted`. Real optimization of a real game requires a reviewed record plus a measured baseline. | Requires hardware and legitimate copies of games |
| B3 | No hardware matrix has been tested. Detection code paths (`src/scan/windows.rs`, `src/scan/dxgi.rs`) have never run on physical hardware. | Requires tester machines |
| B4 | The elevated operation broker does not exist yet. Machine-scoped changes (power scheme, per-app GPU preference) are refused by the user-scoped path. | Design in `docs/architecture.md` |
| B5 | External capture, overlay, upscaling and frame generation are not implemented. The TaxScale and TaxLab panels state this rather than offering controls that do nothing. | Phase 5 and 8 work |
| B6 | Live ETW benchmarking is not implemented. Measurements are imported from a capture file (PresentMon CSV or a JSON interval array). | Needs a permitted ETW consumer |
| B7 | Background component, tray, launch detection and automatic power profiles are not implemented. | Phase 7 work |
| B8 | No code signing certificate is available. An unsigned installer will trigger SmartScreen warnings, which must be documented and never bypassed. | Requires a certificate |

## Detection gaps (non-blocking but user-visible)

- **Dedicated VRAM** is read from DXGI; if DXGI fails, memory is reported unknown and VRAM-specific
  reasoning is withheld rather than guessed.
- **Display refresh rate** is not established; `refresh_hz` is `0` and the UI says so.
- **Physical core count** is inferred from logical processors; SMT layouts can differ.
- **CPU marketing name** comes from `PROCESSOR_IDENTIFIER`, not a CPUID brand string.
- **Temperatures, power draw, utilisation and throttling** come from no interface here: they are
  reported unavailable. No kernel driver is used to fill the gap.
- **GPU driver version** and **Direct3D feature level** are not read yet.
- **Storefronts**: Steam and Epic manifests are parsed. GOG, EA App, Ubisoft Connect, Battle.net and
  Xbox are not implemented; those titles need manual selection.

## Deliberate refusals

- No process injection, hooking, memory editing, binary patching, anti-cheat interaction, overclock
  or firmware change, under any setting.
- No guarantee of zero anti-cheat account risk for any method.
- No simulated interface presented as a working engine: panels show what exists.
- No fabricated benchmark data anywhere in this repository. Test fixtures are named as fixtures and
  carry `Provenance::Simulated` so comparisons refuse them.

## Known technical limits that no implementation removes

- External upscaling cannot see motion vectors or depth buffers, so it cannot match native temporal
  upscalers, and it cannot raise FPS in a CPU-limited game.
- Lowering rendered resolution only helps if the game renders lower; enlarging an existing frame
  saves no rendering work.
- Frame generation does not create responsiveness: 30 rendered FPS plus generated frames is not
  60 FPS of input latency.
- An offline application cannot learn about a newly introduced game restriction until its database
  is updated manually, so unknown builds lose game-specific permissions by design.
