# Contract and render parity CI gates

OpenCut publishes four stable motion-graphics foundation statuses:

- `Contract parity` (`contract-parity`) runs the canonical Rust, Serde, TypeScript, Zod, and MCP fixture-governance boundary.
- `Render parity` (`render-parity`) runs deterministic Linux preview, audiovisual range, export, lifecycle and native raster-cache conformance, verifies instrumented worker/bridge reuse, restores default headless compatibility, validates the report-only benchmark observation, and uploads that exact report.
- `Rules-screen parity` (`rules-screen-parity`) runs one required Linux matrix job per 960x540, 1280x720, and 1920x1080 resolution. The first two run all five ordered states and 25 operations each. The 1920x1080 PR shard checks all five semantic states and renders original and edited through a 500-ms frame preview, audiovisual range preview, and final export: six operations and 56 PR renders in total. Every executed output keeps the reviewed references and assertions.
- `Motion-graphics foundation parity` (`foundation-parity`) always runs after OpenSpec policy validation, contract, render, rules-screen, three-platform correctness, and packaged smoke reach terminal results. It logs all six results plus the policy completion attestation, and fails unless every result is `success`, the attestation is `true`, and the duration assertion passes. Maintainers should configure this aggregate status as the required branch-protection check after the workflow is present on the default branch.

The protected workflow has a 120-minute default elapsed-time budget, measured from the Actions API `run_started_at` timestamp to the final foundation duration assertion. That assertion runs even if an earlier foundation check fails, reports the elapsed minutes and budget, and fails closed if the API or timestamp is unavailable. The temporary 180-minute exception is removed. All required leaf jobs, including the PR rules-screen matrix, have 135-minute job timeouts; foundation retains 10 minutes. Queue time before `run_started_at` and runner teardown after the assertion are outside this metric. In [PR #127's prior run](https://github.com/matiHirCab/AI-Open-Cut/actions/runs/36413057965), the full 1920x1080 shard completed 23 of 25 renders without comparison failure before its 180-minute timeout, motivating the bounded PR sample.

The render gate uses FFmpeg, FFprobe, and DejaVu Sans from the Ubuntu runner packages. Its golden harness is fail-closed through `OPENCUT_GOLDEN_REQUIRED=1`; timing and memory observations remain report-only rather than universal performance budgets. Required CI is verification-only: it must never set `OPENCUT_UPDATE_GOLDENS` or `OPENCUT_CAPTURE_GOLDENS_TO` at workflow, job, or critical-step scope. Updating the canonical goldens or capturing an alternate comparison set remains an explicitly chosen local maintenance operation.

The OpenSpec policy job, all three parity leaf gates, correctness, and packaged smoke use closed reviewed step sequences. OpenSpec validation installs Bun 1.4.0 and Moon 2.3.3 from explicit action inputs before repository checkout, then performs full-history checkout and invokes `bun --config=/dev/null --no-env-file run scripts/run-ci-policy.ts --attest-github-output`. The empty bootstrap config and disabled dotenv loading prevent checkout-controlled `bunfig.toml` preloads or `.env` process controls from running before preflight. The bootstrap validates the workflow and complete Bun/Moon/proto boundary before starting Moon, launches exactly `moon run root:openspec-validate` without a shell, and removes `GITHUB_OUTPUT` from the child environment. The reviewed Moon task runs normalization, policy unit and real-Moon integration tests, strict OpenSpec validation, and a final validation-only structural check in exact order, joined by explicit `&&`; every Bun invocation selects the already-validated `bunfig.toml` and disables dotenv loading. Only the bootstrap may emit `validated=true`, and only after the Moon child exits successfully. Its sole job output remains bound to that step output. Contract parity contains only checkout, pinned toolchain setup, dependency installation, and the canonical contract command. Render parity contains only checkout, deterministic dependency installation, pinned toolchain setup, locked bridge dependency installation, existing native conformance, native raster-cache conformance, strict report validation, and report upload. Additional, duplicate, replaced, or reordered steps are rejected because earlier steps can modify repository evidence or persist environment variables through `GITHUB_ENV`.

The rules-screen PR matrix contains exactly three Linux jobs with `fail-fast: false`, `max-parallel: 3`, and a 135-minute timeout for each shard. Each job installs FFmpeg and the reviewed font, verifies that the exact native test exists, and runs its own resolution with required golden mode and explicit `pr` scope. The original Render parity job still owns all other golden suites, native cache checks, strict report validation, and report upload. The foundation gate requires the PR matrix result alongside OpenSpec, contract, original render, correctness, and packaged smoke results.

The separate [full rules-screen workflow](../.github/workflows/rules-screen-full.yml) runs every Monday at 03:17 UTC on the latest default-branch commit and supports manual `workflow_dispatch`. It uses explicit `full` scope to run all 25 existing 1920x1080 operations with the same references and tolerances and a 240-minute timeout. Failures appear as a failing Actions job with its native timing log; this status is not a PR branch-protection dependency and cannot retroactively block a merged PR. GitHub may delay a scheduled event, and a schedule-only workflow cannot run until its file is on the default branch. Maintainers can manually dispatch it after merge and should review failed or absent weekly runs. The protected policy validator rejects removal or weakening of the workflow definition, but cannot attest that GitHub actually fired a future schedule.

The OpenSpec job result alone is insufficient evidence because GitHub Actions can report a successful conclusion after `continue-on-error` or shell control flow masks a failure. The bootstrap owns the private step-output path and does not expose it to Moon. A failed preflight, process launch, skipped or neutralized task, or nonzero Moon exit therefore leaves the output absent, and the aggregate rejects that missing attestation even if `needs.openspec.result` is `success`.

The preflight also enforces archive-only OpenSpec merge readiness. `openspec/changes` and its canonical `archive` child must be ordinary directories, and every other direct entry—including a file, directory, or symbolic link—is treated as an unarchived change. Such entries are valid during local authoring, but the protected gate rejects all of them before starting Moon and emits no policy attestation until every completed change has been synchronized, verified, and archived.

The canonical `bunfig.toml`, root Moon project, and proto pins are part of the protected execution boundary. The validator requires the reviewed Bun dependency-age policy exactly, while the project disables task inheritance and may not declare project-wide environment, platform, Docker, or toolchain overrides. It also fixes the root workspace mapping, Moon toolchains, and exact `.prototools` versions, rejects remote or alternate configuration, and inventories `.moon/tasks`. Global task files may define tasks for non-root projects, but may not inject a global environment, inherit implicit execution options, or extend unreviewed configuration. Because the bootstrap excludes Bun configuration and dotenv loading before performing these checks, and the validated task keeps dotenv loading disabled, a `bunfig.toml` preload, local `.env` `BASH_ENV`, forged `PATH`, and equivalent project configuration cannot execute first.

This remains a reviewed-code guard rather than a cryptographic trust boundary. The repository is personal and does not use an organization-owned required workflow. Deliberately replacing the workflow and bootstrap together remains subject to code review; `main` must require `@matiHirCab` CODEOWNER approval for the listed policy files in addition to requiring the aggregate status. `pull_request_target` is not used because this policy executes pull-request code.

The workflow and all six required validation jobs plus foundation must omit job-inherited `env` maps entirely, including empty maps. This isolates the reviewed commands from startup hooks and execution overrides such as `BASH_ENV`, `PATH`, `LD_PRELOAD`, `LD_AUDIT`, and `NODE_OPTIONS`, as well as from apparently innocuous inherited metadata. Jobs outside the protected boundary may still declare their own environment. Any variable genuinely required by a protected job must be added to the exact environment map of its authorized step through a coordinated update to the applicable OpenSpec requirement, policy validator, and tests.

## Runner image, build cache and parallel Rust tests

Every protected Linux job, including the correctness matrix's Linux entry and the weekly full rules-screen job, runs on `ubuntu-24.04` rather than `ubuntu-latest`. The reviewed DejaVu Sans font hash and FFmpeg output are properties of the runner image: when `ubuntu-latest` moved to Ubuntu 26.04 in November 2026, the weekly rules-screen job failed with `rules-screen requires the reviewed font` although no repository code changed. Moving to a newer image is a deliberate change that must refresh the reviewed font hash and goldens in the same review.

Contract parity, Render parity, and each correctness platform restore `Swatinem/rust-cache@v2` immediately after the pinned toolchain. The cache holds third-party dependency artifacts only (the action drops workspace crate outputs), and `save-if` restricts saving to `main`, so a pull request can read but never write the cache that later runs restore. The PR rules-screen shards and packaged smoke do not use it because their compile time is small relative to cache transfer and storage.

Correctness runs the workspace's Rust tests with `cargo nextest run --workspace --no-fail-fast` (installed at an exact version by `taiki-e/install-action@v2`) and then runs doctests with `cargo test --workspace --doc`, which nextest does not execute. Nextest runs every test in its own process and schedules all test binaries in parallel, so the job's Rust test time approaches the slowest single test instead of the sum of all binaries. Test selection is unchanged. The release golden command in Render parity selects `--lib`, where its only test lives, so it no longer compiles every integration-test binary in release mode.

## Local reproduction

The contract leaf installs signed desktop link prerequisites before the pinned toolchain, and the canonical package command also runs hermetic desktop compositing tests. Protected preflight requires the regular bridge package source, its complete exact contracts command, and the package Moon tracked input before execution or attestation. Actual GPUI acceptance is separate.

Run the contract boundary from `apps/agent-bridge`:

```sh
bun install --frozen-lockfile
bun run contracts:check
```

Run workflow-policy and OpenSpec validation from the repository root:

```sh
bun --config=bunfig.toml --no-env-file test scripts/ci-duration.test.ts scripts/validate-ci-gates.test.ts scripts/run-ci-policy.test.ts scripts/run-ci-policy.integration.test.ts
bun --config=bunfig.toml --no-env-file run scripts/validate-ci-gates.ts
moon run root:openspec-validate
bun --config=NUL --no-env-file run scripts/run-ci-policy.ts # Windows
# bun --config=/dev/null --no-env-file run scripts/run-ci-policy.ts # Linux
```

On Linux, configure explicit deterministic render dependencies and an absolute report destination before running native parity:

```sh
export OPENCUT_FFMPEG_PATH=ffmpeg
export OPENCUT_FFPROBE_PATH=ffprobe
export OPENCUT_GOLDEN_REPORT_PATH="$(pwd)/target/render-baseline-linux.json"
export OPENCUT_GOLDEN_REQUIRED=1
export OPENCUT_TEST_FONT_PATH=/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf
mkdir -p "$(dirname "$OPENCUT_GOLDEN_REPORT_PATH")"
cargo test --release -p opencut-editor-core --lib renderer::golden::native_golden_render_conformance -- --exact --nocapture
for resolution in 960x540 1280x720 1920x1080; do
  OPENCUT_RULES_SCREEN_SCOPE=pr OPENCUT_RULES_SCREEN_RESOLUTION="$resolution" cargo test --release -p opencut-editor-core --lib renderer::golden::rules_screen::native_rules_screen_resolution_conformance -- --exact --nocapture
done
# Full 1920x1080 evidence after the scheduled workflow reaches the default branch:
OPENCUT_RULES_SCREEN_SCOPE=full OPENCUT_RULES_SCREEN_RESOLUTION=1920x1080 cargo test --release -p opencut-editor-core --lib renderer::golden::rules_screen::native_rules_screen_resolution_conformance -- --exact --nocapture
cargo test -p opencut-headless native_render_lifecycle_survives_edit_undo_redo_reopen_and_isolates_drafts -- --exact
cargo test -p opencut-editor-core --test transform2d
cargo test -p opencut-editor-core --test font_resolution
cargo test -p opencut-editor-core renderer::golden::validate_external_performance_report -- --ignored --exact
```

The policy validator parses the workflow, canonical `bunfig.toml`, Moon project/workspace/toolchains, `.prototools`, global-task inventory, and direct OpenSpec change inventory structurally. It fails if the archive-only state, bootstrap isolation flags, Bun configuration, bootstrap versions or order, a stable job, aggregate dependency, result or attestation assertion, closed protected sequence, exact Moon policy task, mandatory real-Moon regression, approved step property or environment, authoritative command, working directory, failure-propagation rule, deterministic render setting, validation order, or exact upload path is weakened. Critical steps retain exact fail-closed bodies and cannot opt into `continue-on-error`. The existing native conformance step declares exactly its six approved environment variables; the cache step declares exactly FFmpeg, FFprobe, font path, OPENCUT_GOLDEN_REQUIRED=1 and OPENCUT_RASTER_CACHE_TESTS_REQUIRED=1; the report validator only its report path, and the aggregate exactly its six result bindings, completion output, and final duration assertion. A failed, cancelled, skipped, unattested, or over-budget execution therefore reaches a failing aggregate.

## Mandatory native raster-cache evidence

The required render leaf installs bridge dependencies with `bun install --frozen-lockfile` in `apps/agent-bridge`. After the existing native conformance commands, a separate step runs the following from the repository root with explicit FFmpeg/FFprobe and reviewed font paths, `OPENCUT_GOLDEN_REQUIRED=1` and `OPENCUT_RASTER_CACHE_TESTS_REQUIRED=1`:

```sh
cargo test -p opencut-editor-core --lib raster_cach
cargo test -p opencut-headless --features raster-cache-test-hooks --test render_worker
cargo build -p opencut-headless --features raster-cache-test-hooks
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/render-worker-native.test.ts
cargo build -p opencut-headless
cargo test -p opencut-headless
```

This executes cold/warm/fresh native cache conformance and actual avoided raster work across worker/bridge requests. The default rebuild precedes ordinary transport verification; packaged integration/smoke retain their separate default build. Missing tools, font or instrumentation fail the dedicated run. The closed policy rejects removal, substitution, error masking, missing required flags and reordered restoration. Ordinary hermetic unit runs may still skip opt-in native tests; they are not substitutes for this required step.

For local Windows reproduction, use the compatible FFmpeg/FFprobe 7.1.1 executable paths and reviewed `crates/editor-core/tests/fixtures/fonts/DejaVuSans.ttf`, with the same two required flags. Local Windows success does not assert a Linux GitHub Actions run or prove POSIX process containment. Report remote execution separately; do not regenerate goldens to hide environment differences.

## Mandatory native track-matte evidence

The existing native audiovisual/lifecycle step executes these additional commands immediately after font-resolution conformance, on the exact CI head:

```sh
cargo test -p opencut-editor-core --test track_mattes_native -- --nocapture
cargo build -p opencut-headless
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/track-matte-native.test.ts
```

The unchanged six-key environment supplies FFmpeg, FFprobe, font, both required native flags and the golden report path. The default headless build precedes the actual MCP artifact test; its ordinary opt-in skip is not native evidence. The exact protected command validator rejects omission, substitution, successful failure masking and an instrumented build. Existing native/raster-cache commands, default restoration, reports, step sequence, timeouts and duration budgets remain unchanged. These commands require actual execution on the PR head; their presence alone is not a native pass.

The same native step now appends group-compositing proof immediately after the
parameterized-effects proof and before the unchanged cache step:

```sh
cargo test -p opencut-editor-core --test group_compositing_native -- --nocapture
cargo build -p opencut-headless
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/group-compositing-native.test.ts
```

Ten additional negative controls enforce these three commands and the default
headless build. All previous controls and the six-key environment are retained.
See [group compositing](group-compositing.md) for the independent plate and
lifecycle witnesses; mandatory configured execution is separate from hermetic
unit-test skips.
