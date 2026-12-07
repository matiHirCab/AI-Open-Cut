# Verification: add-reveal-comparison-scenes (#212)

Environment: cloud Linux container, Rust 1.97.0, Bun 1.4.x, system FFmpeg, Liberation fonts, base main f7a5839 merged into the branch. Matias has no GitHub Actions minutes (Dec 2026), so remote CI cannot provide evidence; all results below are local runs in this container.

## Conformance (requirement -> evidence)

| Scenario | Evidence |
| --- | --- |
| R1 discover and retrieve | `tests/native-reveal-comparison.test.ts`: resource bytes equal canonical fixture, prompt names the URI, hero JSON stays terminal, no tools, runtime dependencies untouched; catalog inverses and negative controls. MCP integration 46/46. |
| R2 independent instances | `native_reveal_comparison.rs::every_recipe_builds_atomically_with_independent_instances_and_history` (all 3 scenes x 2 variants). |
| R3 swap without cross-wiring | `native_reveal_comparison.rs::comparison_swap_and_replace_keep_side_labels_and_provenance`; native workflow renders swap and replace in both variants. |
| R4 maximum-length text | Core: inclusive bounds 120/40 accepted, 121/41/empty rejected. Native: 60-char title and 120-char subtitle render visible ink with no reported overflow and resolved size <= authored. |
| R5 transparent and small artwork | Native workflow: 512x512 half-transparent PNG and 64x64 PNG centered whole in every frame; transparent half shows frame paint; frame paint just outside artwork. |
| R6 invalid inputs | Core: unknown asset (ASSET_NOT_FOUND), audio asset and out-of-range text (INVALID_ARGUMENT), missing default artwork in a build, invalid tail; project files byte-identical after each failure. |
| R7 stale, lock, history | Core: REVISION_CONFLICT (retryable), TRACK_LOCKED; undo/redo and reopen restore exact content. |
| R8 reuse in two videos | Native workflow: channel_pack_capture from video A, channel_pack_apply to video B with explicit image binding, independent label/artwork edits, pack version unchanged. |
| R9 reject false evidence | Native workflow: swapped-side and blank frames fail the same oracles. |

## Checks

| Command | Result |
| --- | --- |
| `bunx @fission-ai/openspec@1.5.0 validate add-reveal-comparison-scenes --strict` | valid |
| `cargo fmt --all --check` | pass |
| `cargo clippy -p opencut-editor-core --test native_reveal_comparison -- -D warnings` | pass |
| `cargo clippy -p opencut-editor-core -p opencut-headless --all-targets -- -D warnings` | fails only in untouched `tests/solid_graphic_color_slots.rs:284` (clippy::redundant_locals), pre-existing on main |
| `cargo test -p opencut-editor-core -p opencut-headless` | 1638 passed, 0 failed, 12 ignored |
| `bun run typecheck`, `bun run lint` (apps/agent-bridge) | pass |
| `vitest run --config vitest.unit.config.ts` | 1159 passed, 34 failed, 15 skipped. The 34 failures (audio-analysis-lifetime, master-normalization-lifetime, render-worker) fail identically on a clean main worktree in this container (root user process-permission expectations); unrelated to this change. |
| `bun run test:integration` | 46/46 |
| Native workflow (`bun run tests/native-reveal-comparison-workflow.ts`, release headless, the same binary the package copies) | all 6 variants and reuse pass |
| `bun run test:smoke` (assembled package) | 42/42 |
| `bunx @fission-ai/openspec@1.5.0 validate --all --strict` after archive | 81/81 |

## Not covered here

- Desktop (GPUI) build, desktop GUI slot editing for these scenes, and Windows runs: need Matias's machine.
- The packaged smoke and the CI render-parity step do not run the native workflow itself; adding it to CI requires changing governed workflow and policy files, left out of scope.
- Remote CI at the published head: unavailable (no Actions minutes).
