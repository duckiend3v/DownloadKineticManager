# Phase 13 - Video and audio download engine

Phase 13 downloads non-DRM media the user is entitled to save: direct audio
and video files, HLS playlists and static MPEG-DASH manifests. It never
bypasses DRM, encryption, paywalls or access controls.

## Scope

- `crates/media-engine`: a Tauri-independent library.
  - Parses HLS master and media playlists (RFC 8216) and static DASH MPDs.
  - Resolves relative URLs and plans the chosen streams.
  - Downloads segments in bounded parallel with ordered output, retries and
    resume.
  - Remuxes with FFmpeg stream copy and verifies the result with FFprobe.
- Desktop (`apps/desktop/src-tauri/src/media.rs`):
  - Persists media jobs in `media.sqlite` and runs at most two at once.
  - Lists media jobs with file downloads and supports pause, resume, cancel
    and remove.
- Native protocol: `inspectMedia` and `addMedia`. Media operations accept a
  URL query; ordinary downloads still refuse one.
- Extension:
  - Detection of media responses per tab. It is on by default, with host
    access granted at install (ADR-021).
  - A floating "Download Video" button in a closed shadow root.
  - Real quality options from the desktop's inspection.
- Settings: an optional FFmpeg folder. Without it, DKM searches PATH.

## Exclusions

- DRM and encryption: any EXT-X-KEY or EXT-X-SESSION-KEY method other than
  NONE, and any DASH ContentProtection, are reported as `protected`.
- Live streams (no EXT-X-ENDLIST, or MPD `type="dynamic"`) are reported as
  `live`.
- Not supported:
  - Multi-period MPDs.
  - SegmentBase index (sidx) parsing; the whole file is fetched instead.
  - Re-encoding.
  - Subtitles.
  - `blob:` and `data:` URLs. The extension ignores them and uses only the
    network requests the page makes.
- Packaging and bundling FFmpeg (ADR-017).

## Acceptance criteria and evidence

| # | Criterion | Evidence |
| --- | --- | --- |
| A1 | HLS master/media, EXT-X-MEDIA audio, byte ranges, EXT-X-MAP and relative URLs parse correctly | `media-engine` unit tests (`hls.rs`); pipeline `hls_separate_audio_*`, `hls_byte_ranges_*` |
| A2 | DASH SegmentTemplate ($Number$, $Time$ with SegmentTimeline), SegmentList and BaseURL chains parse correctly | unit tests (`dash.rs`); pipeline `dash_*` |
| A3 | Segments download in bounded parallel; output order equals playlist order | pipeline compares per-stream packet MD5 with the source |
| A4 | Failed segments retry with bounded backoff; a 404 fails the job without endless retries | pipeline `transient_errors_are_retried_and_permanent_ones_fail_cleanly` |
| A5 | Pause/cancel stops promptly; resume refetches no completed segment | pipeline `cancelled_job_resumes_without_refetching_completed_segments` |
| A6 | FFmpeg stream copy merges video and audio; FFprobe verifies streams and duration | pipeline output probes; `tools.rs` |
| A7 | Temporary files are removed after success and cancel | pipeline asserts the work directory is gone; desktop `cancel` removes it |
| A8 | Protected, live and non-manifest inputs are refused with a clear code | pipeline `protected_live_and_non_manifest_resources_are_refused`; unit tests |
| A9 | Media jobs persist; interrupted jobs reopen as Paused; queries are redacted in snapshots | desktop `media::tests` |
| A10 | Native media ops validate URL, selection and title before any side effect | `crates/native-host/tests/protocol.rs` media test |
| A11 | Extension records only media responses, bounded per tab; detection is on by default and can be turned off (ADR-021); options come from a validated inspect reply | `tests/media.test.mts` |
| A12 | The button appears only with detected media, and only trusted clicks act | `extension:smoke` on Brave, Chrome and Edge (button by default only on the HLS page; ADR-021); manual live test on Brave, 2026-12-26 (phase-13-checks.txt): no button before detection was on; after it was on, the button and real 720p/360p/audio options appeared, and both jobs completed |
| A13 | Script-fetched page tracks (ADR-022): range parameters collapse, tracks hide behind a manifest, encrypted tracks are refused, video pairs with audio of the same duration, cookies are sent but not saved and dropped on cross-origin redirects | `tracks.rs` unit tests; pipeline `script_fetched_tracks_are_identified_paired_and_merged_with_site_cookies`; protocol `script_fetched_tracks_replace_the_url_and_are_validated`; `tests/media.test.mts`; live TikTok and Facebook downloads on Brave (phase-13-checks.txt) |
| A14 | Identification answers within the native deadline and reuses earlier results | pipeline test (150 ms budget skips the slow file; cache makes no new requests); live TikTok with 7 choices |
| A15 | The button follows the visible, playing video; matching choices are marked; files are named after the post | `tests/media.test.mts` (caption and title rules, ▶ marking); live Facebook reel: 43 s output named after its caption |
| A16 | Extension UI in English and Vietnamese | `tests/i18n.test.mts` |

## Checks

See [phase-13-checks.txt](phase-13-checks.txt).
