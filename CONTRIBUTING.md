# Contributing

Contributions are reviewed for security, licensing and compatibility before merge. The fastest way
in is a reviewed compatibility record; the slowest is a new mechanism, which needs a design discussion first.

## Ground rules

1. No injection, hooking, memory access, binary patching, anti-cheat interaction, overclocking or
   firmware change — in code, in a profile, or in an imported package.
2. New capabilities must go through `policy::review`. A pull request that writes without a
   `Permission` is not merged.
3. Values are validated against a declared domain. Do not clamp silently; refuse and report.
4. Nothing may open a network connection at runtime.
5. Every claim in documentation needs a source; every number in a record needs evidence.

## Compatibility records

A record may only claim `full`/`partial` with a `verified: true` evidence entry, a declared
configuration layout inside the game directory, and at least one writable setting with a domain.
Evidence must name the game build, the game version, the setting, the observed effect and the date.

```json
{
  "id": "example-title",
  "title": "Example Title",
  "store": "steam",
  "builds": ["1.4", "1.5"],
  "classification": "partial",
  "anticheat": null,
  "config": { "relative_path": "settings/graphics.ini", "format": "ini", "section": "Graphics" },
  "settings": [
    { "id": "shadows", "label": "Shadows", "category": "shadows", "key": "ShadowQuality",
      "kind": { "kind": "quality", "min": 0, "max": 3 }, "gpu_cost": 4, "cpu_cost": 1, "writable": true }
  ],
  "evidence": [ { "note": "documented by the developer; key present in a clean profile", "date": "2026-09-04", "verified": true } ],
  "requirements": {},
  "capture_allowed": false, "overlay_allowed": false, "benchmark_allowed": true, "monitoring_allowed": true,
  "notes": ["..."]
}
```

Run `cargo test` and `cargo run --bin taxpatch -- compat <id>` before opening the pull request.

## Code

- Rust: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`. Keep modules small and
  deterministic; add a unit test for every refusal path.
- C#/XAML: `dotnet build`. Keep the interface passive: it may not contain optimization logic.
- Never commit secrets, keys, tokens or personal data. `.taxpatch` samples may not contain game assets.

## Licensing

Contributions are accepted under Apache-2.0. New dependencies need a compatible license, an entry
in `THIRD_PARTY_NOTICES.md` and, for anything redistributed, a reproducible source reference.
