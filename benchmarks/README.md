# Benchmark workspace

Run from the project root in PowerShell 7 with Node and Cargo on PATH.

## Phase 16 DKM versus IDM and A/B runs

```powershell
# Alternate DKM (default and fixed 8) with IDM's command line; -BaselineCli
# adds a second DKM binary, -NoIdm skips IDM, modes staticN/adaptiveN[bK].
pwsh -NoProfile -File benchmarks/idm-compare.ps1 -SizeBytes 1000000000 -Rounds 7 -Vdm 'adaptive,static' -Out work/idm-1GB.jsonl
node benchmarks/p16-idm-sum.cjs work/idm-1GB.jsonl
node benchmarks/p16-sum.cjs work/p09-run/raw-runs.jsonl
```

## Phase 09 reproducible suite, profiling, and IDM import

```powershell
# Full size scaling (10MB..10GB) + 7 network/fault/HTTP2 profiles
pwsh -NoProfile -File benchmarks/run-benchmark.ps1 -Suite all -Rounds 3 -LargeRounds 2 -OutputDir work/p09-run

# Quick subset or paired A/B against a saved baseline binary
pwsh -NoProfile -Command "& ./benchmarks/run-benchmark.ps1 -Suite sizes -Sizes @('100MB','1GB') -Modes @('single','static','dynamic','adaptive') -Rounds 5 -CompareBaseline work/p09-baseline-cli.exe -OutputDir work/p09-ab -SkipBuild"

# Windows phase + CPU/RAM profile (run elevated for WPR .etl capture)
pwsh -NoProfile -File benchmarks/profile-windows.ps1 -OutputDir work/p09-profile -UseWpr

# Re-aggregate raw JSONL into JSON and CSV
node benchmarks/summarize-benchmark.mjs work/p09-run/raw-runs.jsonl --env work/p09-run/environment.json --out-dir work/p09-run

# Standalone server for manual IDM comparison (see docs/IDM-BENCHMARK-GUIDE.md)
node benchmarks/bench-server.mjs --serve --port 18080 --size-mb 100 --protocol http1 --log work/idm-server.jsonl

# Strict import and matched comparison of manual IDM CSV/JSON results
node benchmarks/idm-import.mjs --idm work/idm-results.csv --vdm docs/phase-09-summary.json --out-json work/idm-comparison.json --out-csv work/idm-comparison.csv
```

## Phase 05 request concurrency and pooling

```powershell
cargo test --locked -p download-engine --test connections
cargo test --release --locked -p download-engine --test connections compare_connections -- --ignored --nocapture
```

Run the second command separately without competing workloads. Capture
the JSON lines beginning with an opening brace. Each row includes server
socket counts, workload, configuration, timing and retry observations.
See [protocol and results](../docs/BENCHMARKS.md). The earlier Node runner
uses --fixed so the range scheduler can be compared independently.

## Static and adaptive scheduling

```powershell
cargo build --locked --release -p download-engine --bin velocitydm-cli
node benchmarks/workers.mjs --adaptive
```

Run without competing benchmarks. This starts an isolated loopback server,
alternates the two modes, checks SHA-256 twice and emits JSON Lines. Round
zero is warm-up. The [measurement protocol](../docs/BENCHMARKS.md) describes
the three pacing profiles and decision rule.

## Static worker comparison and large-file verification

```powershell
cargo build --locked --release -p download-engine --bin velocitydm-cli
node benchmarks/workers.mjs
cargo test --locked --release -p download-engine --test ranges large_real_file -- --ignored --nocapture
```

The Node runner starts its own loopback fixture and emits JSON Lines.
Round zero is warm-up. See the [protocol](../docs/BENCHMARKS.md) for
timing boundaries. The separate Rust test needs more than 4 GiB free on
the temporary volume and independently verifies the assembled file.

## Serial memory check

```powershell
cargo build --locked --release -p download-engine --bin velocitydm-cli
pwsh -NoProfile -File benchmarks/measure-memory.ps1
```

The script starts fixture.mjs on an ephemeral loopback port, creates an
isolated directory in work and runs each transfer separately. Allow more
than 4 GiB of free space. The script polls the CLI's Windows PeakWorkingSet64
with a 2 ms wait between checks and records the largest observation.
The source digest is computed independently using .NET from repeated 0x5A
blocks. The CLI must verify this digest before publishing. The harness then
reads the final file independently and checks SHA-256, length and JSON
progress. Verified files are removed. Failed transfers may leave evidence
in the run directory. The default deadline is ten minutes per CLI process.

See [protocol and measurements](../docs/BENCHMARKS.md).
