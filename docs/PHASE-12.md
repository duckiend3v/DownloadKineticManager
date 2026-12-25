# Phase 12 implementation plan

## Review plan

Trace admission, cancellation and replay from the MV3 client to the durable
store. Check stale validators, IPC deadlines, malformed input, orphaned
offers, idle processes, profile isolation and crash replay. Add regression
tests, run locked workspace checks and compare SHA-256 in all three browsers.
Use separate Windows registrations for disposable profiles and preserve the
active application. Exclude further media work.

Build a Rust stdio adapter and shared strict wire schema. Use a bounded SQLite
mailbox in a Windows user-only directory for local IPC. Register trusted IDs
under HKCU. Integrate with the existing desktop queue, reserve replayable
GETs before cancellation and atomically record task ownership in the store.
Keep browser-specific code outside the engine. Exclude authenticated requests,
stream extraction and Firefox. Risks include lost acknowledgements, stale
requests, process lifetime and concurrent launch.

Acceptance requires framing and validation tests, rejected unauthorized
origins, replay without duplicate jobs, cold and running desktop handoff,
tray and restart coverage, offline fallback and browser file SHA-256 checks.
Run workspace checks and record Windows browser versions and limitations.
