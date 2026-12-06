## 1. Approval

- [ ] 1.1 Obtain Matias's approval of proposal, design, delta spec and tasks before merge.

## 2. Editor-core sampled preparation

- [x] 2.1 Add deterministic row-band helpers with serial-order first-error reporting and unit tests.
- [x] 2.2 Parallelize layer resampling, source-over composition, RGBA-to-linear loading and sRGB serialization through the helpers; reuse identical adjacent pixel encodings.
- [x] 2.3 Add exact cross-frame reuse (recycled buffers, once-decoded stills, unchanged-frame bytes) with unit tests for refill, reuse, disabled retention and trimming.
- [x] 2.4 Factor side-effect-free `composition_memory_bytes` from `certify_composition_memory`; trim retained reuse memory before each visible layer and after each frame; disable retention for mask, matte, group and single-frame intents.
- [x] 2.5 Pipeline frame production and encoder writes through a rendezvous hand-off in `SystemProcessExecutor::prepare_visual_stream`, preserving order, typed failures and child cleanup.

## 3. Verification

- [x] 3.1 Benchmark before/after 1080p exports for title-only, solid-plus-titles and video-plus-still-plus-title projects; confirm byte-identical outputs.
- [x] 3.2 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test -p opencut-editor-core` in the cloud container (no GitHub Actions minutes available).
- [ ] 3.3 Run the remaining AGENTS.md suites (workspace tests including desktop, bridge typecheck/lint/unit/integration/smoke). Not yet run: the change touches only editor-core sampled preparation with no contract change; to run before archival.
- [x] 3.4 Run strict OpenSpec validation; only this active change may be reported by the archive-only gate.
- [ ] 3.5 Verify, synchronize and archive the change after approval.
