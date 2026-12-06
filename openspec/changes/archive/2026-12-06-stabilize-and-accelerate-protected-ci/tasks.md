## 1. Fix the red default branch

- [x] 1.0 Add `rust-toolchain.toml` selecting the `.prototools` Rust version with Clippy and rustfmt, and a regression in `scripts/validate-ci-gates.test.ts` that keeps the pins equal.
- [x] 1.1 Pin every protected Linux job, the correctness matrix's Linux entry, and the weekly full rules-screen job to `ubuntu-24.04`.
- [x] 1.2 Apply a 20-second runner deadline to the seven real-child cases in `apps/agent-bridge/tests/known-text-alignment.test.ts`; keep the provider deadlines and every assertion.

## 2. Reduce protected CI time

- [x] 2.1 Add the main-only `Swatinem/rust-cache@v2` step after the pinned toolchain in Contract parity, Render parity and correctness.
- [x] 2.2 Replace serial correctness Rust tests with pinned `cargo-nextest` (`--no-fail-fast`) plus `cargo test --workspace --doc`.
- [x] 2.3 Add `--lib` to the optimized native golden command.

## 3. Policy and documentation

- [x] 3.1 Extend `scripts/validate-ci-gates.ts` with the pinned runner, cache, nextest and golden rules, and add regressions in `scripts/validate-ci-gates.test.ts`.
- [x] 3.2 Add the exact inverse projection `scripts/ci-speed-workflow-projection.ts` to the frozen-workflow proof in `scripts/motion-release-policy.test.ts`, with rejection regressions.
- [x] 3.3 Document the runner, cache and nextest decisions in `docs/ci-parity-gates.md`.

## 4. Verification

- [x] 4.1 Run the CI policy tests, `scripts/validate-ci-gates.ts`, and strict OpenSpec validation.
- [x] 4.2 Run `cargo fmt --check --all`, strict workspace Clippy, `cargo nextest run --workspace --no-fail-fast`, and `cargo test --workspace --doc` locally on Linux.
- [x] 4.3 Run bridge typecheck, lint and the focused known-text alignment suite.
- [x] 4.4 Archive this change. The pull request's protected workflow (all three correctness platforms, render, rules-screen, contract, smoke and the foundation duration assertion) is the remaining acceptance evidence.

## Verification evidence (local Linux, Rust 1.97.0 via rust-toolchain.toml, on main f7a58396)

- `cargo fmt --check --all` and `cargo clippy --workspace --all-targets -- -D warnings`: pass.
- `cargo nextest run --workspace --no-fail-fast`: 1682 passed, 14 skipped, 490 s on 4 cores.
- `cargo test --workspace --doc`: pass (the workspace currently has no doctests).
- Bridge `bun run typecheck`, `bun run lint`, and `tests/known-text-alignment.test.ts` (26/26): pass.
- CI policy tests (validate-ci-gates, ci-duration, run-ci-policy, run-ci-policy integration, motion-release, platform-renderer, Windows startup): pass.
- Not verifiable locally: Windows and macOS correctness, hosted cache behavior, and the protected Moon gate (Moon is not installed here). The pull request's protected workflow supplies that evidence.
