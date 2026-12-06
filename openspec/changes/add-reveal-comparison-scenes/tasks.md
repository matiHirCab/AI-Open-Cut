## 1. Approval and baseline

- [ ] 1.1 Obtain Matias's explicit approval of proposal, design (including the D3 choice), delta spec and tasks before any executable, contract or test edit. Refresh main and open PRs (#229, tool-shrinking PR) and record the base commit.

## 2. Canonical fixture (contract first)

- [ ] 2.1 Author `contracts/native-reveal-comparison-v1.json` (three recipes x two variants, slots, safe areas, caps, provenance, sample times) and add its ownership entry in `contracts/contract-ownership-v1.json`. Validate: `bun run contracts:check` (from `apps/agent-bridge`).

## 3. Core scenario tests (editor-core, no production change)

- [ ] 3.1 Add `crates/editor-core/tests/native_reveal_comparison.rs` driving the fixture through ordinary core operations: instantiate each recipe/variant, two independent instances, comparison swap without cross-wiring, long text shrink/overflow without truncation, transparent and missing artwork, invalid-batch rollback, stale revision, locked track, undo/redo/reopen. Run: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p opencut-editor-core --test native_reveal_comparison`, then `cargo test --workspace`.

## 4. Bridge discovery (agent-bridge)

- [ ] 4.1 Register the read-only resource and append the prompt pointer; update MCP catalog, prompt pins and parity consumers. Add `apps/agent-bridge/tests/native-reveal-comparison.test.ts`. Run: `bun run typecheck`, `bun run lint`, `bun test`, `bun run contracts:check`, source MCP integration.

## 5. Native workflow and reuse

- [ ] 5.1 Add `apps/agent-bridge/tests/native-reveal-comparison-workflow.ts`: real headless plus FFmpeg, both variants, frame and range render with independent pixel oracles (artwork centered and whole, labels on correct sides, palette, text inside safe area), frame/range parity, and two-project reuse through channel-pack capture/apply. Run it with `OPENCUT_HEADLESS_PATH` pointing at `cargo build --release -p opencut-headless` output, plus packaged smoke.
- [ ] 5.2 Document usage in `docs/` (resource, slots, safe areas, artwork bound, swap, reuse via packs).

## 6. Verification and archive

- [ ] 6.1 Run all required checks (`moon run root:openspec-validate`, Rust fmt/clippy/workspace tests, TypeScript typecheck/lint/unit, contracts, MCP integration, packaged smoke). Record results in `verification.md`; list GUI slot editing on Windows as pending manual evidence.
- [ ] 6.2 Verify conformance, sync specs and archive the change; open the PR and leave merge to Matias.
