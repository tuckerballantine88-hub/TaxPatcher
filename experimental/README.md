# TaxLab — experimental research

Nothing in this directory is enabled, loaded or reachable from the application. There are no
experimental features in this build.

Reserved for research that must never be confused with stable functionality:

- Custom spatial reconstruction and adaptive sharpening (TaxScale Sharp/Fusion).
- Lightweight local neural reconstruction (TaxScale Neural), including overhead measurement.
- Adaptive resolution strategies using only supported game controls (TaxScale Dynamic).
- External frame interpolation (TaxFrame Motion), including artifact and latency assessment.
- Hardware-adaptive prediction from the local learning store.

Rules for anything placed here:

1. Disabled by default; requires explicit, separate consent to enable.
2. Subject to the same `policy::review` enforcement as stable code — no bypass path exists.
3. Independently reversible; a failed experiment leaves no residue.
4. Labeled as experimental everywhere it appears, including in diagnostics and exports.
5. Never presented as a stable feature, and never used to justify shipping an incomplete core.
6. An algorithm is adopted only when measurements show an advantage over the simpler alternative it
   replaces; otherwise it is documented as a negative result.

When an item is implemented, it moves out of this directory with tests and measurements, or it is
removed with a note explaining why.
