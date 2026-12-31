# Architecture

## Layers

```
TaxPatcher.exe (WPF, asInvoker)  ──stdin/stdout JSON──►  taxpatch.exe (Rust core)
                                                            │
        ┌───────────────────────────────────────────────────┼─────────────────────────┐
        │                                                   │                         │
   model / compat / engine                            policy (TaxShield)        vault (TaxVault)
   scan / games (TaxScan, TaxLibrary)                 deny-by-default            journal + backups
   bench (TaxBench)                                   no bypass                   conflict-aware restore
   patch (TaxPackage)                                                             
```

The interface holds no logic of its own: it runs `taxpatch` with explicit arguments and renders the
JSON that comes back. Policy enforcement lives in the core, so a UI defect cannot create an
unchecked write path. A future elevated broker sits beside the core and accepts only enumerated
operation identifiers.

## Modules

| Module | Responsibility | Key types |
| --- | --- | --- |
| `model` | Shared vocabulary: hardware, settings, domains, plans, presets | `HardwareProfile`, `SettingSpec`, `OptimizationPlan` |
| `compat` | Bundled database, build matching, effective permissions | `GameRecord`, `Capabilities`, `CompatDb` |
| `policy` | The single gate for any mutating operation | `review`, `Operation`, `Permission` |
| `engine` | Bottleneck assessment, plan generation, quality recovery | `build_plan`, `assess`, `plan_digest` |
| `ini` | Bounded INI editing that preserves formatting | `IniDocument` |
| `vault` | Transactions, backups, conflict-aware restore | `Vault`, `Transaction`, `RestoreReport` |
| `patch` | `.taxpatch` envelope, digest, validation | `parse`, `seal`, `PatchPayload` |
| `bench` | Frame-time statistics, gate, comparison | `Summary`, `Verdict`, `RunRecord` |
| `scan` | Hardware detection with provenance | `detect`, `Detection` |
| `games` | Local launcher manifest parsing | `discover`, `parse_steam_manifest` |

## Approval and transaction flow

1. `plan` produces an `OptimizationPlan` and `plan_digest` (SHA-256 over canonical JSON).
2. The interface shows each proposal, its current value and its reason. Changes start unapproved.
3. `apply --approve <digest>` recomputes the digest and refuses any plan whose digest differs: the
   approval is bound to the exact document the user saw.
4. For each change: read file → parse → check current value → `policy::review` → edit in memory →
   `Vault::stage` (copy + digest) → `Vault::write` (re-verify digest, durable temp, rename, readback)
   → journal.
5. On any failure the journal is marked failed and earlier steps remain restorable.
6. `restore` refuses any target whose current digest is not the post-image digest, so later edits by
   the user or the game are preserved and reported as conflicts.

## Privilege model (specified, not yet implemented)

- UI, discovery, parsing, AI and Lab run as the invoking user.
- Machine-scoped changes are performed by a one-shot elevated broker behind a UAC prompt.
- The broker accepts operation IDs plus bounded values only; it resolves targets from installed
  policy and re-validates state, consent and rollback immediately before acting.
- Startup is a per-user entry; there is no permanently elevated service.
- Until the broker exists, `Operation::WriteWindowsSetting` reports `Elevation::Machine` and is
  refused by the user-scoped path.

## TaxScale (specified, not implemented)

Native upscaling through a game's own settings first; driver features as guidance unless a documented
interface exists; external spatial upscaling via `Windows.Graphics.Capture` into GPU-resident
textures, an HLSL spatial pass and DXGI flip presentation. No injection. Motion vectors and depth are
not available externally, and no claim is made that it matches native temporal upscaling.

## Offline compatibility updates

Bundled snapshot compiled into the binary (`include_str!`), validated on every start. A signed
offline update format with a pinned public key is specified for later; an update may add records but
never new code or new mechanisms.
