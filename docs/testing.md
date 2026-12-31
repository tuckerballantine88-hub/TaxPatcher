# Testing and evidence

Nothing in this document is a result. It defines how results are produced and where they are
published, so that a claim can always be traced to a run.

## Automated, in CI

| Level | Where | What it proves |
| --- | --- | --- |
| Unit | `src/**/mod tests` | Policy denial, domain rejection, INI formatting preservation, vault conflict refusal, patch schema rejection, statistics and gate thresholds |
| Integration | `tests/pipeline.rs` | Plan → approval → journaled write → byte-exact restore; a later edit blocks restore; restricted records never reach a writer; packages reject foreign/tampered content; simulated runs are never called improvements |
| Harness | `taxpatch self-check` | The bundled database parses, denial works, a real edit lands and restores, and a summary computes — against a temporary fixture only |
| Build | `.github/workflows/ci.yml` | Format, clippy (warnings denied), tests, desktop build, installer build, checksums |

Simulated fixtures are always labelled `Provenance::Simulated`; `bench::compare` refuses them.

## Manual, on hardware

Each published result must record: OS build, CPU, GPU, driver version, RAM, display, power source,
game and build, compatibility record revision, preset, target, capture method, warm-up, sample length,
run count, and any thermal soak. A comparison needs the same hardware, game build, target and scene.

Proposed comparison protocol (calibration pending): alternate baseline and candidate runs, three
comparable 120 s captures each after warm-up, publish every run, report failures and regressions.

Proposed gate per run (from the Phase 0 proposal): mean ≥ 98% of target, p99 ≤ 1.25× the frame budget,
≤ 0.1% of intervals over twice the budget, no safety or responsiveness regression. Long thermal runs
are required on portables.

## Hardware matrix to be covered

Intel integrated graphics · AMD integrated graphics · older dedicated GPUs · modern NVIDIA · modern
AMD · Intel discrete where available · ≤ 8 GB RAM systems · older quad-core CPUs · Windows handhelds ·
Windows 10 22H2 · Windows 11 · ARM64 where feasible. Untested cells are published as untested.

## Offline verification

- Core and harness open no sockets (no networking code is compiled in).
- The desktop application makes no external requests (no such code exists).
- Installer downloads nothing.
- Runtime verification: capture a process-level network trace while using the application for ten
  minutes and confirm the only traffic belongs to the original launcher the user started.

## Accessibility verification

Keyboard-only traversal, visible focus, Narrator names on every interactive control, high-contrast,
DPI changes, window resizing, reduced-motion behaviour, and controller navigation (planned).

## Resource verification

Measure the combined resident set of every TaxPatcher process, idle CPU and GPU over 30 minutes after
settling, and peak usage during a scan and a plan. Target: below ~50 MB combined, near-zero idle
CPU/GPU. Report the actual numbers, including when they miss.
