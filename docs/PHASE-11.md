# Phase 11 plan

Build the Chromium MV3 client for DKM (formerly VelocityDM). Keep the
native host, desktop registration, installer and Firefox adapter separate.
Use only extension-owned UI, a module service worker, optional grants for
individual sites, and an isolated scan of the current document on demand.
Default to browser ownership. Require explicit approval for links, independent
GET evidence and a durable desktop reservation for an existing transfer.
Limit metadata, message sizes and concurrency. Test browser fallback,
filters, exclusions, POST, duplicate attempts, termination and lost replies.
Verify the unpacked build in disposable browser profiles. Record which
browsers and native paths were actually exercised.
