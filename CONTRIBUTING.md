# Contributing to DKM

Thank you for helping. DKM is a Windows download manager whose value rests
on correctness: a download is complete only when its bytes are verified,
and a claim about speed needs a measurement. Please read this guide and
[AGENTS.md](AGENTS.md), which holds the engineering rules every change
follows.

## Before you start

- For anything larger than a small fix, open an issue first and describe
  the problem, the proposed change and how you will test it.
- Changes to the agreed stack or architecture (see
  [Decisions](docs/DECISIONS.md)) need the maintainer's approval and a new
  decision record.
- Report security problems privately as described in
  [SECURITY.md](SECURITY.md), never in a public issue.

## Set up

Follow [Build from source](README.md#build-from-source) and the
[development guide](docs/DEVELOPMENT.md). In PowerShell 7 the environment
script puts the pinned toolchain and the repository tools on `PATH`:

```powershell
. .\scripts\environment.ps1
$env:PATH = (Get-DevPath) + ";$PWD\.dev-tools\cargo-tools\bin"
```

## Rules for changes

- Keep the engine crates (`crates/*`) free of UI and Tauri dependencies.
- No `unsafe` code; the workspace forbids it.
- Keep blocking disk and CPU work off Tokio workers; bound every queue,
  channel and concurrency level; give every network operation a timeout
  and cancellation.
- Never disable TLS verification, never execute downloaded files, never
  log credentials, cookies, query values or signed URLs.
- Do not hardcode paths, secrets or configuration; resolve them at runtime.
- Mocks and fixtures belong in tests only.
- Code, comments, identifiers and documentation are written in English.
- Preserve unrelated work; keep each pull request to one concern.

## Tests and checks

Every change comes with tests for its success and failure paths. Before
opening a pull request, run what CI runs:

```powershell
pnpm format:check
pnpm lint
pnpm typecheck
pnpm test
pnpm build
pnpm extension:build
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Performance changes need before-and-after measurements following the
[benchmark protocol](docs/BENCHMARKS.md), with the raw results committed.
Any comparison with another download manager must use the same protocol.

## Pull requests

- Describe what changed, why, and how it was tested, with the commands and
  their results.
- Update the documentation the change affects, the
  [changelog](CHANGELOG.md) under "Unreleased", and
  [Known issues](docs/KNOWN_ISSUES.md) when a limitation is added or
  removed.
- CI must be green. A reviewer may ask for more evidence before merging.

By contributing you agree that your work is released under the
[MIT License](LICENSE).
