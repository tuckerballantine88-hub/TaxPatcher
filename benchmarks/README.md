# Benchmarks

No measurement has been recorded in this repository. That is deliberate: an empty folder is
honest, an invented number is not.

A published run is a JSON file produced from a real capture:

```json
{
  "format_version": 1,
  "label": "baseline",
  "provenance": "measured",
  "captured_unix": 0,
  "game_id": "example-title",
  "game_build": "1.4",
  "hardware_fingerprint": "<from `taxpatch scan`, engine::hardware_fingerprint>",
  "config_digest": "<settings snapshot or plan digest>",
  "target_fps": 60,
  "summary": { "frames": 7200, "elapsed_ms": 120000, "...": "produced by `taxpatch bench summarise`" },
  "notes": ["driver, scene, power source, thermal state, run order"]
}
```

Rules for anything stored here:

1. `provenance` must be `measured`. Simulated and estimated runs are for development only and are
   rejected by `bench::compare`.
2. Baseline and candidate must share game id, build, hardware fingerprint and target.
3. Every run of a comparison is published, including failures and regressions.
4. No screenshots. Statistics and configuration only.
5. Report the conditions: driver version, scene, display mode, power source, ambient temperature.
