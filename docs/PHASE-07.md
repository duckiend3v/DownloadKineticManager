# Phase 07 plan

Extend the existing writer and range scheduler with opt-in durable jobs.
Use bundled SQLite, migrations, per-job OS leases, WAL and FULL commits.
Keep the transient API, admission budgets and no-clobber publication.
Expose the lifecycle through the headless library and a CLI. Exclude UI,
media and browser integration.

Require synced prefix digests before cursor commits, verified suffixes on
resume, safe replacement on identity changes, controllable cancellation,
URL renewal and startup reconciliation of partial and published files.
Kill child processes during transfer, in a transaction and around rename.
Check failures including network loss, disk exhaustion, altered or missing
partials, changed validators, ignored ranges and collisions. Compare with
independent source hashes. Record workspace checks and Windows limitations.

## Review plan

Audit the Store, writer, scheduler, transport and CLI against the Phase 07
criteria. Exercise path replacement, hard links, rejected probes, control
races and recovery of earlier records. Require independent hashes, retained
checkpoints, no writes to unrelated files and truthful terminal states.
Check migrations and cancellation without weakening the transient pipeline.
Repeat workspace checks, Windows process kills and release regressions.
Exclude UI work, new phases and performance tuning.
