# Security policy

TaxPatcher is an optimizer, not a game modification tool. The boundary below is enforced in code
(`src/policy.rs`, `src/patch.rs`, `src/vault.rs`) and is not configurable at runtime: there is no
advanced mode, imported profile or registry value that relaxes it.

## What TaxPatcher never does

- Injects code or libraries into any process, hooks game APIs, reads or writes game memory.
- Modifies game executables, protected assets, shaders, or DRM.
- Bypasses, disables or conceals anything from anti-cheat, security software or Windows protections.
- Overclocks, changes voltages, modifies firmware or drivers, or writes undocumented registry keys.
- Executes anything it imported: `.taxpatch` files and compatibility databases are parsed as data.
- Opens a network connection. There is no telemetry, update check or remote service.

## What it may do, and how it is gated

| Action | Enforced by |
| --- | --- |
| Write a declared setting to a documented game config | `policy::review` + verified build evidence + declared domain + approval |
| Change a Windows preference | same, plus the elevated broker for machine scope |
| Capture a window / show an overlay / benchmark | independent per-record permission, `Elevation` declared |
| Restore a pre-state | journal entry, backup digest check, conflict refusal |

Every mutating path calls `policy::review` and acts only on `Ok(Permission)`. Unknown mechanisms,
unknown keys, values outside a declared domain, and builds without verified evidence are denied.

## Elevated operations

The interface runs as the invoking user (`asInvoker` in the manifest). It never elevates itself.
Installing takes a normal UAC prompt; machine-scoped operations are meant to be carried out by a
separate bridge that accepts only enumerated operation identifiers and bounded values — never a
command line, script, executable path or arbitrary registry target. **That broker is specified but
not implemented in this build**, so no machine-scoped operation is reachable from the application
today.

## Reporting a vulnerability

Open a private security advisory on the GitHub repository, or a minimal issue asking for a private
channel if advisories are unavailable. Do not include exploit details in a public issue. Include the
affected component, the version, a description of the impact and, where possible, a reproducer.
Please allow 90 days before disclosure.

## Imported content

`.taxpatch` packages and compatibility databases are untrusted input. A package's SHA-256 digest
detects corruption only; it is not a signature and confers no trust. Original values for restoration
are always captured from the machine being modified, never from a package.
