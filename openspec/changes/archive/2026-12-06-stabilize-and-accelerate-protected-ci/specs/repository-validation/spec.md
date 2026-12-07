## ADDED Requirements

### Requirement: Pinned Rust toolchain resolution
The repository MUST contain a `rust-toolchain.toml` whose channel equals the Rust version pinned in `.prototools` and which declares the Clippy and rustfmt components, so every cargo invocation in CI and locally uses the pinned toolchain instead of a runner's preinstalled default. Repository validation MUST fail when the two pins differ or the file is missing or declares other settings.

#### Scenario: Hosted runner ships a newer default toolchain
- **WHEN** a hosted runner's default Rust toolchain is newer than the pinned version
- **THEN** formatting, Clippy, build, and test commands still run with the pinned toolchain and its Clippy lints

#### Scenario: Pins diverge
- **WHEN** `rust-toolchain.toml` is missing, names a different channel than `.prototools`, or omits Clippy or rustfmt
- **THEN** the CI policy tests fail

### Requirement: Pinned protected Linux runner image
Every protected Linux job in the required OpenCut workflow, the Linux entry of the correctness matrix, and the weekly full rules-screen job MUST run on the reviewed `ubuntu-24.04` image rather than a floating alias. Repository policy validation MUST reject a floating or different Linux image for any of those jobs. Moving to another image MUST be a reviewed change that refreshes image-dependent font hashes and goldens together.

#### Scenario: Accept the pinned image
- **WHEN** every protected Linux job, the correctness matrix's Linux entry, and the weekly job declare `ubuntu-24.04`
- **THEN** policy validation accepts the runner configuration and every existing gate keeps executing unchanged

#### Scenario: Reject a floating image
- **WHEN** any protected Linux job, the correctness matrix, or the weekly job declares `ubuntu-latest` or another unreviewed image
- **THEN** policy validation rejects the workflow before the protected gate can succeed

### Requirement: Default-branch-only Rust dependency cache
Contract parity, Render parity, and each correctness platform MUST restore the pinned `Swatinem/rust-cache@v2` action immediately after the pinned toolchain step, unconditionally and with exactly `save-if: ${{ github.ref == 'refs/heads/main' }}`, so pull-request runs can read but never write cache entries. Policy validation MUST reject a missing, moved, conditional, duplicated, differently pinned, or pull-request-writable cache step. The cache MUST NOT change any command, test selection, environment, or failure propagation.

#### Scenario: Restore the cache on a pull request
- **WHEN** a pull-request run reaches a protected job with the reviewed cache step
- **THEN** it restores any default-branch dependency artifacts, runs the unchanged commands, and saves nothing

#### Scenario: Reject a writable or weakened cache
- **WHEN** the cache step saves from any ref other than `main`, becomes conditional, is moved, duplicated, or uses another action
- **THEN** policy validation rejects the workflow

### Requirement: Parallel Rust workspace tests with doctests
Each correctness platform MUST install `cargo-nextest` at the exact reviewed version through the pinned installer action, then run `cargo nextest run --workspace --no-fail-fast` followed by `cargo test --workspace --doc`. Together these MUST execute every workspace test and doctest that `cargo test --workspace` previously executed. Policy validation MUST reject an unpinned installer, a fail-fast or masked run, removed doctests, or a reordered sequence.

#### Scenario: Run all Rust tests in parallel
- **WHEN** a correctness platform reaches its Rust test steps
- **THEN** nextest runs every workspace test binary concurrently, reports every failure without stopping early, and the doctest step runs every doctest

#### Scenario: Reject weakened Rust test execution
- **WHEN** the nextest version is unpinned, `--no-fail-fast` is removed, a failure is masked, doctests are removed, or the steps are reordered
- **THEN** policy validation rejects the workflow

### Requirement: Bounded fake transcription-provider worker tests
Every known-text alignment test that exercises the fake transcription worker through its real child-process boundary MUST have a bounded runner deadline longer than the provider's configured request deadline, without changing the provider deadline or weakening any assertion. The correctness job MUST fail when those tests report a wrong result, an unexpected provider timeout, or an unhandled runner deadline.

#### Scenario: Worker starts within its provider deadline on a loaded runner
- **WHEN** a supported correctness runner exercises a real-child alignment, queueing, cancellation, timeout, recovery, or close case
- **THEN** the provider reports the outcome before the runner deadline and the same assertions execute

#### Scenario: Unexpected worker stall or incorrect result
- **WHEN** a real-child case exceeds its provider deadline unexpectedly or returns a result that violates an assertion
- **THEN** the test fails within its bounded runner deadline and the correctness job fails

## MODIFIED Requirements

### Requirement: Protected optimized golden command
Repository policy MUST pin the exact optimized native golden command for non-rules-screen suites inside the existing required Render parity step, exact optimized native test discovery and execution commands inside every PR rules-screen matrix job, and exact optimized full 1920x1080 test discovery and execution inside the weekly workflow. The optimized native golden command MUST select only the editor-core library target, which contains its test, so it does not compile unrelated integration targets in release mode. All other approved Render parity commands, environments, cache and report ordering, failure propagation, and publication guarantees MUST remain unchanged. A test selector that matches zero tests MUST fail rather than silently count as a successful shard or scheduled run.

#### Scenario: Accept reviewed split optimized commands
- **WHEN** both render jobs contain their exact approved optimized commands and protected environments
- **THEN** CI policy validation accepts the workflow without weakening the required render or foundation gates

#### Scenario: Reject altered or empty render selection
- **WHEN** a native command is removed, made optional, selects zero tests, changes profile or target, or moves outside its protected step
- **THEN** CI policy validation or explicit discovery fails before the protected foundation gate can succeed
