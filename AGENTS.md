# DKM - Download Kinetic Manager engineering rules

These rules apply throughout DKM - Download Kinetic Manager (formerly
VelocityDM), a high-performance Windows download manager. Competing with
Internet Download Manager (IDM) is a product goal. Any claim of parity or
superiority requires comparable measurements.

## Agreed stack

- Engine: stable Rust, Tokio and Reqwest.
- Windows desktop: Tauri 2, React, TypeScript, Vite, Tailwind CSS and shadcn/ui.
- Client state and queries: Zustand and TanStack Query.
- Persistence: SQLite.
- Browser integration: Manifest V3 and Native Messaging.
- Media processing: FFmpeg.
- Build and package management: Cargo and pnpm.

## Engineering principles

1. Keep the download engine independent of the desktop UI. It must run and
   be testable without Tauri or a browser.
2. Build the core engine in Rust. Never delegate downloads to IDM, aria2c
   or another download manager.
3. Prioritize performance, stability, recovery and data integrity. Reject
   optimizations that silently compromise correctness.
4. Separate responsibilities into modules. Apply SOLID where it helps.
5. Use the simplest design that meets the current requirements. Introduce
   abstractions only for a concrete need.
6. Do not hardcode data, paths, configuration or secrets. Resolve paths at
   runtime, validate settings and keep sensitive values out of logs.
7. Production must use real data and measured progress and speed. Keep mocks
   and fixtures confined to tests.
8. Never count placeholders, TODOs, stubs or simulated functionality as
   completed work.
9. Prefer safe Rust. Explain each unsafe operation, its safety invariants and
   why safe alternatives are insufficient. Test those invariants.
10. Keep blocking disk operations and CPU-heavy work off Tokio runtime workers.
11. Bound concurrency, queues and channels. Define backpressure and shutdown
    behavior for each producer.
12. Give every network operation timeouts, cancellation and explicit error
    handling, including body reads, redirects and retry waits.
13. Always verify TLS certificates and hostnames. Never bypass verification.
14. Honor HTTP semantics, server limits and rate limits. Bound retries and
    respect applicable Retry-After instructions.
15. Obtain user approval before changing the agreed stack or architecture.
    Record approved changes in [Decisions](docs/DECISIONS.md).
16. Write code, comments, identifiers and technical documentation in English.
17. Communicate with the user and report results in Vietnamese.
18. Define acceptance criteria and appropriate unit and integration tests for
    every implementation phase. Require actual test evidence for completion.
19. Inspect existing code, configuration, tests and local changes before editing.
    Preserve unrelated user work.
20. Stop at the requested phase boundary. A roadmap entry does not authorize
    implementation of the next phase.

## Workflow for every phase

1. Read this file, [Architecture](docs/ARCHITECTURE.md), all related design
   documents and decisions, [Roadmap](docs/ROADMAP.md),
   [Progress](docs/PROGRESS.md), [Known issues](docs/KNOWN_ISSUES.md) and
   [Benchmarks](docs/BENCHMARKS.md) as relevant.
2. Inspect the repository, working tree, applicable instructions, manifests,
   dependencies, existing behavior and available checks.
3. Write an implementation plan with scope, exclusions, affected files,
   risks, acceptance criteria and tests for success and failure paths.
4. Implement all requested behavior and its tests within that scope.
5. Run the repository formatter, linter, type checker, unit tests and
   integration tests for affected components. Use Cargo and pnpm scripts
   defined by the project. Include Windows checks for platform-specific work.
6. Fix failures, rerun affected checks and review the final changes.
7. Update relevant documentation and progress. Record commands, environment,
   revision or file set, outcomes, failures and links to retained evidence.
   Identify skipped or blocked checks and explain why.
8. Report changed files, checks and results, limitations, unresolved risks and
   acceptance status in Vietnamese. Stop before the next phase.

## Completion policy

Map every acceptance criterion to a successful, reproducible test result.
Keep the phase open while required evidence is missing or a criterion fails.
Documentation checks validate documentation only. A build alone cannot
establish runtime behavior. Follow the benchmark protocol before comparing IDM.
