/** Test-only inverse for the approved pinned-runner, Rust-cache and parallel Rust test workflow changes. */
export const PINNED_LINUX_RUNNER = "ubuntu-24.04";
const PINNED_RUNNER_OCCURRENCES = 7;
export const RUST_CACHE_STEP = `      - name: Restore Rust build cache
        uses: Swatinem/rust-cache@v2
        with:
          save-if: \${{ github.ref == 'refs/heads/main' }}
`;
const RUST_CACHE_OCCURRENCES = 3;
const NEXTEST_STEPS = `      - name: Install cargo-nextest
        uses: taiki-e/install-action@v2
        with:
          tool: cargo-nextest@0.9.152
      - name: Rust tests
        run: cargo nextest run --workspace --no-fail-fast
      - name: Rust doctests
        run: cargo test --workspace --doc
`;
const SERIAL_TESTS = `      - name: Rust tests
        run: cargo test --workspace
`;
const LIB_GOLDEN = "cargo test --release -p opencut-editor-core --lib renderer::golden::native_golden_render_conformance";
const ALL_TARGET_GOLDEN = "cargo test --release -p opencut-editor-core renderer::golden::native_golden_render_conformance";

const exactlyOnce = (source: string, needle: string, label: string): void => {
  if (source.split(needle).length !== 2) {
    throw new Error(`${label} must occur exactly once at its approved location`);
  }
};

export const restoreCiSpeedWorkflowPredecessor = (source: string): string => {
  if (source.split(PINNED_LINUX_RUNNER).length !== PINNED_RUNNER_OCCURRENCES + 1 || source.includes("ubuntu-latest")) {
    throw new Error("Every protected Linux runner must use the approved pinned image");
  }
  if (source.split(RUST_CACHE_STEP).length !== RUST_CACHE_OCCURRENCES + 1) {
    throw new Error("Rust build cache must occur exactly at its three approved jobs");
  }
  exactlyOnce(source, NEXTEST_STEPS, "Parallel Rust tests and doctests");
  exactlyOnce(source, LIB_GOLDEN, "Library-only optimized golden command");
  return source
    .replaceAll(PINNED_LINUX_RUNNER, "ubuntu-latest")
    .replaceAll(RUST_CACHE_STEP, "")
    .replace(NEXTEST_STEPS, SERIAL_TESTS)
    .replace(LIB_GOLDEN, ALL_TARGET_GOLDEN);
};
