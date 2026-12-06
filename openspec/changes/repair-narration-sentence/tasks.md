## 1. Approval and canonical cases

- [x] 1.1 Obtain explicit approval of proposal, design, delta specs and tasks before executable edits; record artifact SHA-256 in approval.md.
- [ ] 1.2 Author canonical `narration-repair-v1` positive/negative cases (shorter/equal/longer, gap fit/fail, ripple, collisions, locks, stale revision, blank/oversized text) independently of live output; register owner and consumers.

## 2. Core

- [ ] 2.1 Model: repair input/plan/record DTOs; schema 49 constant and migration with forged/future negative tests across current/history/draft.
- [ ] 2.2 Pure `plan_repair` and shared `build_candidate`, with unit tests for every timing scenario and source-span splice.
- [ ] 2.3 `commit_narration_repair` single staged transaction, reusing tracked import, marker and caption helpers; tests for one undo step, undo/redo/reopen, late-failure rollback, stale revision, unchanged-region structural diff.
- [ ] 2.4 Preview range render from candidate with no project/history/asset writes; test asserts byte-identical project dir before/after.

## 3. Transport and bridge

- [ ] 3.1 Headless operations and TypeScript schemas; headless-protocol and parity tests.
- [ ] 3.2 Bridge `NarrationRepairWorkflow`: pinned-request resolution, preflight, retained synthesis, plan, preview, lease/accept/discard, uncertainty quarantine and reconcile; unit tests with fake provider.
- [ ] 3.3 MCP tools and mcp-surface catalog/digest; integration test preparing, previewing, accepting and discarding through a real headless with a fake WAV provider.
- [ ] 3.4 Docs: `docs/narration-blocks.md` repair section, agent-bridge tool docs.

## 4. Verification

- [ ] 4.1 Native audio/timing parity: actual headless + FFprobe confirm item/asset durations and placements match the plan for shorter/equal/longer, keep and ripple.
- [ ] 4.2 Full required suites: cargo fmt, workspace strict clippy, cargo test --workspace; bridge typecheck, lint, test:unit, contracts:check, test:integration, test:smoke; bun test scripts; pinned OpenSpec strict validation. Record limitations (no real Kokoro/whisper on Linux).

## 5. Closure (ordered, not checkboxes)

5.1 Prearchive protected gate, `$openspec-verify-change`, independent conformance review.
5.2 Sync and archive this change, rerun protected gate and strict validation, push, update the PR. No merge or deployment.
