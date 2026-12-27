# DKM development guide

## Quick start

Requirements: Windows 10/11 x64, PowerShell 7.2+, Visual Studio Build
Tools with the C++ workload, rustup (the toolchain in
`rust-toolchain.toml`, 1.91.1, installs itself), Node.js 24+ and pnpm 11
(`corepack enable`). Optional: FFmpeg for media tests, Chrome, Edge or
Brave for the extension smoke test.

```powershell
. .\scripts\environment.ps1          # puts the pinned tools on PATH
$env:PATH = (Get-DevPath) + ";$PWD\.dev-tools\cargo-tools\bin"
pnpm install --frozen-lockfile
pnpm desktop dev                       # desktop app with hot reload
```

`pnpm desktop dev` builds the native host sidecar first
(`apps/desktop/scripts/sidecar.mjs`). Use `DKM_DATA_DIR` for an isolated
profile while another DKM is running.

## Repository layout

| Path | Contents |
|---|---|
| `crates/download-engine` | Segmented engine, adaptive control, SQLite job store, CLIs `velocitydm-cli` and `velocitydm-jobs` |
| `crates/http-transport` | Reqwest client, proxy profiles, ranges, redirects, file names, diagnostics |
| `crates/media-engine` | HLS, DASH and page tracks, FFmpeg merge |
| `crates/native-host` | `dkm-native` Native Messaging host |
| `crates/shared-types` | Types shared by the crates, Mark-of-the-Web |
| `apps/desktop` | Tauri 2 app (`src-tauri`) and React UI (`src`) |
| `apps/browser-extension` | MV3 extension |
| `tests` | TypeScript unit tests and browser smoke tests |
| `benchmarks` | Benchmark server and harnesses |
| `scripts` | Environment, native host and release scripts |

## Checks

Run the same checks as CI before every pull request:

```powershell
pnpm format:check; pnpm lint; pnpm typecheck; pnpm test
pnpm build; pnpm extension:build
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --locked
cargo deny check; cargo audit; pnpm audit --prod
$env:DKM_BROWSER = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
pnpm extension:smoke                   # needs a Chromium browser
```

Production installers: `pnpm desktop build` (set `CARGO_TARGET_DIR` to a
separate folder if a built `dkm.exe` is running). Signing and publishing
are described in [Release](RELEASE.md) and the
[release checklist](RELEASE-CHECKLIST.md).

## Durable jobs on Windows (CLI)


Use a private local directory. The database, WAL, shared-memory sidecar
and per-job lock files belong together. Do not edit them manually.
Before upgrading, stop all older clients and back up the database using
SQLite backup tooling. Opening a v1 database upgrades it to v2. Older
clients cannot open v2. Keep unrecognized partials for manual inspection.
Run these PowerShell commands from the repository root with Cargo on PATH.

```powershell
cargo build --release --locked -p download-engine --bin velocitydm-jobs
$jobs = Resolve-Path ./target/release/velocitydm-jobs.exe
$db = Read-Host 'Database file in an existing directory'
$out = Read-Host 'New output file including its name'
$url = Read-Host 'Source URL' -MaskInput
$url | & $jobs --db $db start 1 $out --workers 8
```

Use a unique positive job number. Supply --sha256 followed by a trusted
64-digit hex digest at start when available. Press Ctrl+C once while
running and wait for the paused message. The following are independent
commands for inspecting, resuming, renewing an expired link or cancelling.

```powershell
& $jobs --db $db list
& $jobs --db $db resume 1
(Read-Host 'Current URL' -MaskInput) | & $jobs --db $db resume 1 --renew
& $jobs --db $db cancel 1
& $jobs --db $db cancel 1 --delete
```

Each invocation reconciles interrupted jobs before acting. Resume explicitly
after restart. Provide the URL again if it had a query or fragment. A job
already owned by another process returns Busy. Pause it there first.
Cancel is terminal and retains the partial unless --delete is specified.
The library also supports active cancellation via Control::cancel. Keep
the Control clone, signal once and await Store::run. Store::list reports
committed bytes. Live watch updates report written bytes.

Run the Windows child-process tests from their parent. They kill only
their own fixture processes. The standalone ignored child needs the parent
environment and is not a separate test command.

```powershell
cargo test --release --locked -p download-engine --lib transfer::store::tests -- --nocapture
cargo test --release --locked -p download-engine --test persistence
```

## Run the headless CLI

Use an authorized HTTP or HTTPS URL and an existing parent directory. The
destination can be an explicit new file or an existing directory. The latter
requires a safe name from the response or URL. No existing file is replaced.

```powershell
. ./scripts/environment.ps1
$env:PATH = Get-DevPath
cargo build --locked --release -p download-engine --bin velocitydm-cli
$url = Read-Host 'Source URL'
$output = Read-Host 'Destination'
./target/release/velocitydm-cli.exe $url $output --workers 8 --retries 2
```

Choose `--workers` from 1 through 64. The default is 8. A value of 1 forces
serial mode. The engine may use fewer workers for tiny files or fall back to
one when the origin cannot safely serve ranges. The final JSON reports
the successful plan's worker count and consumed retries. `--retries` is a
shared budget for transient requests and interrupted segments, default 2.
Use 0 to disable retries.
The large-file test and benchmark commands are in the
[benchmark guide](../benchmarks/README.md).

The default controller starts at up to two requests and grows toward
`--workers`. Use `--fixed` for a known server allowance or a controlled
comparison. Server overload still reduces admission. Use `--pool-idle-ms`
(30000 by default) for idle HTTP connections and `--keepalive-secs` (15)
for TCP probes. Zero disables the respective feature. Read inactivity is
configured separately via `--idle-ms`.

For library callers, NetworkConfig::new keeps explicit limits fixed for
compatibility. Use with_adaptive(true) and with_pool on that configuration
per download. DownloadConfig::default enables adaptive admission. Configure
shared capacity with ConnectionManager::new(global, per_host) and
Engine::with_connections(manager.clone(), jobs). These three limits use
NonZeroU16. Clone task.monitor() before starting a download, then call
snapshot() for counters and per-worker rates, including after failures.
Use manager.host_bps(task.source()) for the source host or pass the final
URL after a redirect. TCP observations can be unavailable on some transports.

To enable work stealing, add `--dynamic`. Static range layout is the default.

```powershell
./target/release/velocitydm-cli.exe $url $output --workers 8 --dynamic --min-segment-bytes 1048576 --split-cooldown-ms 150 --max-splits 8 --request-cost-ms 25
```

These are the defaults for dynamic mode. The minimum must be positive.
The attempt budget accepts 0 through 255. Zero disables splits while keeping
the initial size cap. The request cost is a lower bound per replacement.
The final JSON includes `splits`, aggregate `worker_idle_ms`, `tail_ms`
and `peak_imbalance_bytes`. See [architecture](ARCHITECTURE.md) for definitions.

Set `--sha256` to a trusted 64-digit hexadecimal SHA-256 for pre-publication
integrity verification. Without it, the CLI reports a digest for comparison.
Options `--max-redirects`, `--connect-ms` and `--idle-ms` default to 10, 10000
and 30000 respectively. Zero redirects disables following redirects. Timeouts
must be positive. Ctrl+C requests cancellation. Await exit before inspecting
the destination. A nonzero exit indicates failure or cancellation.

JSON events include state, written bytes, average bytes per second and ETA
in seconds when available. Missing totals and estimates are unknown. Use
the published event and exit code for completion. A final byte count alone
does not imply success. Signed URLs passed as arguments may be visible to
other local tools. Avoid sensitive URLs on shared machines.

```powershell
cargo test --locked -p http-transport -p download-engine -p shared-types
pwsh -NoProfile -File benchmarks/measure-memory.ps1
```

Rust tests run isolated loopback HTTP/HTTPS servers on ephemeral ports. The
optional Windows memory check needs the release CLI, Node and over 4 GiB of
free space. See [benchmark instructions](../benchmarks/README.md).

## Run Phase 01

From the repository root, use the Windows environment below. Install workspace
dependencies before launching the Tauri CLI. Keep both lockfiles in Git.

```powershell
. ./scripts/environment.ps1
$env:PATH = Get-DevPath
pnpm.cmd install --frozen-lockfile
pnpm.cmd desktop dev
```

The development host connects to the loopback Vite URL in tauri.conf.json.
Use the following sequence for a self-contained frontend and desktop checks.
Ordinary Cargo builds without custom-protocol expect the development server.

```powershell
pnpm.cmd format:check
pnpm.cmd lint
pnpm.cmd typecheck
pnpm.cmd test
pnpm.cmd build
cargo fmt --all -- --check
cargo build --workspace --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked --all-features
pnpm.cmd desktop build --debug --no-bundle
pnpm.cmd smoke:desktop
```

The smoke test launches target/debug/dkm.exe with a disposable
WebView2 profile and a loopback debug port. Playwright checks the actual
rendered response and refresh button against the host log. The test closes
the process and removes its profile. Ordinary launches do not enable that port.
Use Node 24 LTS or newer supported LTS for the native TypeScript test runner.
To test only the headless crates, run
`cargo test --locked -p download-engine -p shared-types`.
Run `pnpm.cmd extension:build` for the unpacked MV3 client. See the
[extension guide](BROWSER-EXTENSION.md) for permissions and smoke tests.

## Check the workstation

Use a trusted checkout on Windows x64 with PowerShell 7.2 or newer. Run from
the project root. No administrator session is needed for the checks.

```powershell
pwsh -NoProfile -File scripts/check-env.ps1
pwsh -NoProfile -File scripts/check-env.ps1 -Json
pwsh -NoProfile -File scripts/setup-dev.ps1
```

Both entry points default to an audit. Exit 0 requires all checks to pass.
Exit 1 means the workstation needs attention. Inspect the named failures.
JSON includes executable paths and may contain user information. Redact it
before sharing. The checker uses an isolated temporary Cargo project, performs
offline checks and removes the project afterwards. It does not need a Git repo.

The Rust smoke test must build and execute a Windows program printing
`rust-ok`. A GNU fallback can demonstrate that the compiler works while the
MSVC failure remains visible. The Node check executes JavaScript, verifies 42,
checks x64 and the runtime LTS flag and requires Node 24 or newer for
the full workspace. The Rust probe uses edition 2024 and reads the
minimum compiler version from the root workspace manifest.
Check the [Node lifecycle](https://nodejs.org/en/about/previous-releases)
before selecting a release. The LTS flag alone cannot detect end of support.

## Repair only missing dependencies

1. For missing **MSVC or SDK**, first obtain administrator approval. Use the
   [Visual Studio Build Tools installer](https://visualstudio.microsoft.com/visual-cpp-build-tools/).
   Modify an existing installation if available. Select **Desktop development
   with C++**, MSVC x64/x86 tools and a supported Windows 10 or 11 SDK with
   headers, libraries and resource compiler. Restart the terminal and rerun
   the check. Git's link.exe cannot link Rust MSVC programs.
2. For **Rust**, use the existing stable MSVC toolchain. The scripts also
   search the default rustup toolchain directory. If absent, follow
   [Rust installation](https://rustup.rs/) after approval for any system
   changes. When rustup is available, inspect `rustup show` and add only missing
   components with `rustup component add rustfmt clippy --toolchain stable-msvc`.
   Recheck local components when changing compiler versions.
3. For **Git**, **Node LTS** or **pnpm**, try an existing executable in the
   current session first. Consult [Git for Windows](https://git-scm.com/download/win),
   [Node.js](https://nodejs.org/en/download) and [pnpm](https://pnpm.io/installation)
   if absent. Ensure pnpm runs with the chosen Node version. A bundled pnpm
   wrapper may use its own Node runtime.
4. For **WebView2**, verify the Evergreen Runtime using
   [Microsoft's distribution guide](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution).
   The checker reads the registered runtime version. It does not launch a webview.
   Follow the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/)
   for Windows. Use CLI major 2. Verify an actual desktop build in its own phase.
5. For **FFmpeg**, use a trusted [Windows build](https://ffmpeg.org/download.html)
   or the local option below. The audit checks the executable version only.

## Optional project-local bootstrap

```powershell
pwsh -NoProfile -File scripts/setup-dev.ps1 -InstallLocal
pwsh -NoProfile -File scripts/setup-dev.ps1 -InstallLocal -GnuProbe
```

Run the second form only for a diagnostic GNU build when MSVC linking fails.
These commands can download missing tools. They use curl.exe, tar.exe, the
installed stable x64 MSVC rustup manifest, Node and pnpm. Rust archives are
verified against that manifest and the Gyan FFmpeg archive against its HTTPS
SHA-256 sidecar. pnpm installs the Tauri CLI with lifecycle scripts disabled.
The CLI and FFmpeg versions can change on fresh installs. Package managers
may write their normal user caches. No installer, persistent PATH edit,
execution policy change or default Rust target change is performed.

Local files live in ignored `.dev-tools/`. The setup records an existing pnpm
wrapper directory there for reuse by ordinary terminals. If it moves, refresh
`.dev-tools/pnpm-directory.txt` with the trusted directory containing pnpm.cmd.
A missing Rust manifest or an incompatible existing executable requires manual
repair. Review failures and rerun the audit. Ctrl+C interrupts the operation.

For interactive use, activate discovered tools in the current session only.

```powershell
. ./scripts/environment.ps1
$env:PATH = Get-DevPath
cargo --version
pnpm.cmd --version
tauri.cmd --version
ffmpeg -version
```

## Storage controls and release measurements

Use one shared Engine with with_connections for multiple jobs and with_disk
for its payload budget. The CLI accepts --block-kib (64, 128, 256, 512 or
1024), --memory-mib (at least four blocks) and --preallocate (opt-in for
known sizes). The storage log reports allocation, queue and write counters.

Run from the repository root on Windows x64 with PowerShell 7 and the
development PATH. Select a fresh result filename for each measurement.

```powershell
./benchmarks/disk.ps1 -Rounds 5 -OutputFile work/disk.jsonl
node benchmarks/disk-summary.mjs work/disk.jsonl
./benchmarks/disk.ps1 -Large -Rounds 5 -OutputFile work/large.jsonl
node benchmarks/disk-summary.mjs work/large.jsonl
cargo test --release --locked -p download-engine --test ranges large_real_file -- --ignored --exact --nocapture
```

The last test uses the system temporary directory and needs over 4 GiB
free. The storage matrix uses the workspace volume. Avoid competing disk
loads. See [benchmarks](BENCHMARKS.md) for metrics and limitations.

## Verification and formatting

```powershell
pwsh -NoProfile -File scripts/test-env.ps1
Invoke-ScriptAnalyzer -Path scripts -Recurse
```

The second command requires PSScriptAnalyzer. Use its Invoke-Formatter for
PowerShell. Rustfmt reads rustfmt.toml. Prettier reads .prettierrc.json and
.prettierignore. Keep generated files and local binaries out of version control.
The test script checks the audit contract and requires working Rust checks,
a native smoke run and Node execution. Its exit code is independent of full
MSVC readiness. See [current evidence](PROGRESS.md).
