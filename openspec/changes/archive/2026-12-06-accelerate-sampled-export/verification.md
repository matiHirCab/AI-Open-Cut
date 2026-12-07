# Verification

Approval is recorded in approval.md. Verified on branch `claude/project-thread-xaaisf` rebased on main f7a5839 in a 4-core Linux cloud container (rustc 1.97.0, FFmpeg 6.1.1). GitHub Actions minutes were unavailable, so all checks ran locally.

## Requirement and scenario traceability

| Scenario | Implementation and coverage |
| --- | --- |
| Export the same project with and without acceleration | Release `opencut-headless` exports of three 1080p projects (one title; solid + two titles; video + still + title) have MD5-identical MP4s on main and on this change. Unit tests `parallel_serialization_matches_serial_pixel_encoding`, `parallel_rgba_loading_matches_serial_transfer`, `parallel_source_over_matches_serial_rows` and `row_bands::*` prove band results equal serial results bit for bit. Existing render conformance and golden tests pass unchanged. |
| Report the first invalid pixel deterministically | `parallel_source_over_reports_the_first_serial_failure`, `row_bands::first_error_is_reported_in_row_major_order`. |
| Reuse unchanged frames and still images exactly | `frame_reuse::unchanged_frame_reuses_exact_bytes_and_changed_frame_reencodes`, `still_images_decode_once_when_enabled`, `recycled_buffers_are_fully_refilled`. |
| Keep retained reuse memory inside the certified ceiling | `frame_reuse::fit_within_trims_retained_memory_to_the_allowed_headroom`, `disabled_reuse_retains_nothing`; `prepare` trims before each visible layer using `composition_memory_bytes` (shared arithmetic with `certify_composition_memory`, whose existing budget tests pass unchanged) and disables retention for masks, mattes, groups and frame intents. |
| Preserve encoder failure behavior | Existing `epic6_raster_port_requires_exact_rgba_and_propagates_exit_status`, sampled-preparation failure and preparation-progress tests pass against the pipelined writer. |

## Check results

- `cargo fmt --all -- --check`: pass.
- `cargo clippy --workspace --all-targets -- -D warnings`: fails only with errors that fail identically on main f7a5839 (`needless_range_loop` in untouched editor-core code under the CI clippy, and `redundant redefinition of a binding locked` in `tests/solid_graphic_color_slots.rs`). No new findings from this change.
- `cargo test --workspace --release` (desktop system libraries installed): 1703 passed, 0 failed, 14 ignored.
- `apps/agent-bridge`: `bun install --frozen-lockfile`, `bun run typecheck`, `bun run lint` pass. `bun run test:unit` (debug headless built): 1189 passed, 15 skipped. Without a child subreaper, 34 process-lifetime tests fail in this container because PID 1 does not reap killed descendants; this is environmental, matches earlier recorded verification, and they pass when run under a subreaper.
- `bunx @fission-ai/openspec@1.5.0 validate --all --strict --no-interactive`: pass.

## Not run

Bridge integration/smoke suites, contracts check and Python worker tests: this change touches no bridge, contract, MCP or provider code. Render parity and rules-screen CI jobs fail on main with "requires the reviewed font" before rendering; they fail identically on this branch.

## Evidence limitations

Benchmarks are wall-clock on a shared 4-core container; absolute times vary, speedup ratios are indicative. Video sources still decode one FFmpeg process per frame (non-goal).
