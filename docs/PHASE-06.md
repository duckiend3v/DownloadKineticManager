# Phase 06 implementation plan

## Review plan

Compare the workspace with the delivered archive. Trace buffer ownership,
writer lifetime, progress publication, cancellation, volume checks and the
benchmark evidence chain. Add reproductions for dropped callers, delayed
consumers, budget contention and invalid benchmark input. Require no late
publication before commit, release of reservations, responsive Tokio timers,
preserved hashes and honest sample accounting. Recheck the workspace,
Windows release tests and storage measurements. Keep persistence and new
product features outside this review.

## Original implementation plan

Scope the changes to shared error types, the headless transfer path, its
tests, benchmark runner and engineering notes. Keep the reviewed CLI as a
baseline. Exclude persistence, browser and UI work.

1. Bound application payload buffers across jobs before issuing requests.
   Exercise cancellation, resource release, short bodies and range handoff.
2. Check space on the destination volume and reserve known lengths. Preserve
   coverage and no-clobber publication under disk failures and cancellation.
   Test Windows sharing and access errors, exhausted space and restart.
3. Instrument writes, allocation, copies, waits and durability. Compare five
   block sizes, pooled and fresh assembly, serial and concurrent jobs, delayed
   storage, and isolated positioned versus queued writes. Verify final hashes.
4. Accept tuning only with measured evidence. Run workspace checks and
   large-file regression. Document limits including filesystem races, process
   memory outside the payload budget and cache effects.
