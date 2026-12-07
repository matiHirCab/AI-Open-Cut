## Context

The protected workflow is validated structurally by `scripts/validate-ci-gates.ts`, and `scripts/motion-release-policy.test.ts` freezes `bun-ci.yml` through test-only inverse projections. Every workflow change therefore needs a validator rule, regressions, and an exact inverse. Branch protection requires only `Motion-graphics foundation parity`, which requires all six leaf jobs to succeed.

## Goals / Non-Goals

**Goals:** make `main` green again without weakening any gate; cut protected wall time substantially; keep every change pinned by policy so it cannot drift silently.

**Non-Goals:** path-filtered skipping, removing or moving suites off the PR path, restructuring Render parity's protected sequence, the Windows preview-disposal investigation, and image upgrades.

## Decisions

- **Select the pinned toolchain with `rust-toolchain.toml`.** `moonrepo/setup-toolchain` installs Rust 1.97.0 through proto, but plain `cargo` still uses rustup's default toolchain, which on hosted images is the latest stable. A toolchain file makes rustup select 1.97.0 for every cargo command on every platform and installs Clippy and rustfmt for it. Fixing the new 1.100 lints instead was considered; it would leave the toolchain floating so the next Rust release could break `main` again. Upgrading Rust stays a deliberate change to both pins.

- **Pin `ubuntu-24.04` instead of updating the font hash.** The font hash, FFmpeg build and every render golden were reviewed on 24.04. Updating to 26.04 would require recapturing goldens and reviewing visual drift, which is a separate maintenance task. Vendoring the font was considered; it would not cover FFmpeg drift. GitHub supports 24.04 images until 2029, and a future upgrade becomes an explicit reviewed change.
- **Only Linux is pinned.** Windows and macOS correctness runs hermetic tests without system fonts or FFmpeg (Requirement: Portable Transform2D correctness), so image moves there do not invalidate evidence.
- **Main-only dependency cache.** `Swatinem/rust-cache@v2` caches `~/.cargo` and third-party `target` artifacts keyed by job, OS, toolchain and lockfile, and drops workspace crate artifacts. `save-if: github.ref == 'refs/heads/main'` prevents pull-request code from writing entries that protected runs restore, and keeps the repository under its cache quota. Rules-screen and packaged smoke compile little, so they skip the cache to save quota.
- **cargo-nextest for correctness.** Nextest runs each test in its own process and runs binaries concurrently. `cargo test` runs the roughly 60 test binaries one after another, so wall time is the sum (about 25 minutes on Linux, dominated by `reference_scene` at 395 s, the library tests at 366 s and `narration_fixture` at 216 s). With nextest it approaches the slowest test. `--no-fail-fast` preserves complete evidence. Doctests run separately because nextest does not execute them. The installer pins an exact version.
- **`--lib` on the release golden command.** Its selector matched one library test and zero tests in every integration binary, yet `cargo test --release` compiled all of them. `--lib` keeps the identical selection while avoiding those release builds.
- **20-second runner deadline for real-child transcription tests.** Mirrors the reviewed TTS fixture decision: the runner deadline must exceed the provider's request deadline so the provider, not Vitest, reports the outcome.

## Risks / Trade-offs

- Nextest's process-per-test model could expose tests that share fixed temporary paths across binaries. Local verification runs the complete workspace under nextest; the three-platform correctness job is the acceptance evidence.
- Parallel test execution raises peak memory. Hosted runners have 16 GB (Linux, Windows) and 7 to 14 GB (macOS); a memory-related failure would be addressed by a nextest test-group limit, not by removing tests.
- The first run after merge saves the cache; pull requests opened before that see no speed-up.

## Migration Plan

Merge after the protected workflow passes. Reverting restores the previous workflow, validator and test deadline together. No data or contract migration applies.

## Open Questions

None.
