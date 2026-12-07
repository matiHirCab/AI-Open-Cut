## Why

The default branch has been red since 2026-10-21 and pull-request CI takes 50 to 130 minutes. Four distinct causes keep `main` red:

- The Windows correctness job failed when two real-child fake transcription tests in `known-text-alignment.test.ts` reached Vitest's five-second default deadline, which equals the provider's own five-second request deadline ([job 119452437870](https://github.com/matiHirCab/AI-Open-Cut/actions/runs/39666383443/job/119452437870)). This is the same failure class that `stabilize-windows-speech-provider-tests` fixed for the TTS fixture.
- `ubuntu-latest` moved to Ubuntu 26.04 in November 2026. Its DejaVu Sans package has a different hash, so the weekly full rules-screen workflow fails with `rules-screen requires the reviewed font` ([run 46431098628](https://github.com/matiHirCab/AI-Open-Cut/actions/runs/46431098628)). Every PR rules-screen shard and the render goldens use the same runner font and FFmpeg, so the next protected run would fail the same way.
- The repository pins Rust 1.97.0 in `.prototools`, but has no `rust-toolchain.toml`, so `cargo` on hosted runners resolves to the image's preinstalled stable toolchain. On 2026-12-06 that was Rust 1.100, whose Clippy rejects `needless_range_loop` in editor-core on all three platforms ([job 146246787102](https://github.com/matiHirCab/AI-Open-Cut/actions/runs/47701641148/job/146246787102)); the same workspace is clean under the pinned 1.97.0 Clippy.
- The non-required Windows platform renderer preview-disposal sentinel loss is under separate investigation in the `isolate-windows-preview-disposal-safety` change (PR #233) and is out of scope here.

CI is slow because no job caches Rust builds and the correctness job runs every Rust test binary serially. On the last `main` run, Rust tests took 28, 44 and 46 minutes on Ubuntu, Windows and macOS, about 25 minutes of it serial test execution on Linux, and Render parity spent 15.5 minutes compiling every editor-core integration target in release mode to run one library test.

## What Changes

- Add `rust-toolchain.toml` selecting the `.prototools` Rust version with Clippy and rustfmt, so every cargo invocation uses the pinned toolchain, and a policy regression that keeps the two pins equal.
- Pin every protected Linux job and the weekly full rules-screen job to `ubuntu-24.04`, the image on which the reviewed font hash and goldens were produced.
- Give the seven real-child known-text alignment worker tests an explicit 20-second runner deadline above the provider's five-second request deadline, without changing provider deadlines or assertions.
- Restore a dependency-only Rust build cache (`Swatinem/rust-cache@v2`) in Contract parity, Render parity and each correctness platform, saved only from `main`.
- Run correctness Rust tests with an exact-version `cargo-nextest` (`--no-fail-fast`) so test binaries execute in parallel, plus `cargo test --workspace --doc` for doctests that nextest does not run.
- Add `--lib` to the optimized native golden command, whose only selected test is in the library target.
- Extend the CI policy validator, its regressions, and the frozen-workflow predecessor projection to pin and verify each change.

No test, job, assertion, timeout, aggregate dependency or duration budget is removed. Non-goals: path filters (the single required aggregate needs every leaf to succeed), splitting Render parity into parallel jobs, vendoring the font, and changing the non-required motion workflows.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `repository-validation`: Require pinned Rust toolchain resolution, a pinned Linux runner image, a main-only dependency cache, parallel Rust test execution with doctests, a library-scoped optimized golden command, and bounded real-child transcription fixture deadlines.

## Impact

Affects `rust-toolchain.toml` (new), `.github/workflows/bun-ci.yml`, `.github/workflows/rules-screen-full.yml`, `scripts/validate-ci-gates.ts` and its tests, `scripts/motion-release-policy.test.ts` with a new test-only projection, `apps/agent-bridge/tests/known-text-alignment.test.ts`, and `docs/ci-parity-gates.md`. No public contract, persisted data, production code or dependency manifest changes.
