import { existsSync, lstatSync, readdirSync, readFileSync } from "node:fs";
import { extname, join } from "node:path";

const DEFAULT_WORKFLOW = ".github/workflows/bun-ci.yml";
const LINUX_RUNNER = "ubuntu-24.04";
const RUST_CACHE_ACTION = "Swatinem/rust-cache@v2";
const RUST_CACHE_SAVE_CONDITION = "${{ github.ref == 'refs/heads/main' }}";
const NEXTEST_INSTALL_ACTION = "taiki-e/install-action@v2";
const NEXTEST_TOOL = "cargo-nextest@0.9.152";
const SCHEDULED_RULES_SCREEN_WORKFLOW = ".github/workflows/rules-screen-full.yml";
const DEFAULT_BUN_CONFIG = "bunfig.toml";
const DEFAULT_MOON_CONFIG = "moon.yml";
const DEFAULT_MOON_WORKSPACE_CONFIG = ".moon/workspace.yml";
const DEFAULT_MOON_TOOLCHAINS_CONFIG = ".moon/toolchains.yml";
const DEFAULT_MOON_TASKS_DIRECTORY = ".moon/tasks";
const DEFAULT_PROTO_CONFIG = ".prototools";
const DEFAULT_OPENSPEC_CHANGES_DIRECTORY = "openspec/changes";
const OPENSPEC_ARCHIVE_DIRECTORY = "archive";
const AGENT_BRIDGE_DIRECTORY = "apps/agent-bridge";
const AGENT_BRIDGE_PACKAGE = "apps/agent-bridge/package.json";
const CONTRACTS_COMMAND = "bun run typecheck && cargo test -p opencut-headless && cargo test -p opencut-editor-core --test channel_style_packs && cargo test -p opencut-editor-core --test narration_profiles && cargo test -p opencut-editor-core --test narration_blocks && cargo test -p opencut-editor-core --test native_role_team && cargo test -p opencut-editor-core --test native_motifs && cargo test -p opencut-editor-core --test solid_graphic_color_slots && cargo test -p opencut-editor-core --test master_normalization && cargo test -p opencut-editor-core --test audio_analysis && cargo test -p opencut-editor-core --test audio_bus_ducking && cargo test -p opencut-editor-core --test audio_bus_dsp && cargo test -p opencut-editor-core --test audio_events && cargo test -p opencut-editor-core --test sound_events && cargo test -p opencut-editor-core --test audio_buses && cargo test -p opencut-editor-core --test speech_markers && cargo test -p opencut-editor-core --test mask_models --test track_mattes --test blend_modes --test parameterized_effects --test group_compositing_models --test ordered_effect_stacks --test preview_review --test motion_blur_sampling --test inherited_animation_timing --test animation_channels --test vector_primitives --test shape_items --test svg_ingestion --test procedural_grids --test repeaters --test rich_text_documents --test font_resolution --test masked_hero_reveal_models --test speech_alignment && cargo test -p opencut-desktop desktop_compositing && vitest run --config vitest.unit.config.ts tests/native-role-team.test.ts tests/native-motif-pack.test.ts tests/solid-graphic-color-slots.test.ts tests/master-normalization.test.ts tests/master-normalization-lifetime.test.ts tests/audio-analysis.test.ts tests/audio-analysis-resources.test.ts tests/audio-analysis-lifetime.test.ts tests/audio-bus-ducking.test.ts tests/audio-bus-dsp.test.ts tests/audio-events.test.ts tests/semantic-sound-events.test.ts tests/audio-buses.test.ts tests/contracts.test.ts tests/channel-packs.test.ts tests/narration-profiles.test.ts tests/narration-blocks.test.ts tests/narration-blocks-workflow.test.ts tests/narration-blocks-cli.test.ts tests/mask-models.test.ts tests/mask-rendering.test.ts tests/track-mattes.test.ts tests/blend-modes.test.ts tests/parameterized-effects.test.ts tests/group-compositing.test.ts tests/ordered-effect-stacks.test.ts tests/preview-review.test.ts tests/motion-blur-sampling.test.ts tests/inherited-animation-timing.test.ts tests/animation-channels.test.ts tests/extended-visual-animation.test.ts tests/vector-primitives.test.ts tests/shape-items.test.ts tests/svg-ingestion.test.ts tests/procedural-grids.test.ts tests/repeaters.test.ts tests/rich-text-documents.test.ts tests/text-layout.test.ts tests/advanced-text-layout.test.ts tests/render-worker.test.ts tests/artifact-responses.test.ts tests/speech-alignment.test.ts tests/known-text-alignment.test.ts tests/speech-markers.test.ts tests/desktop-compositing.test.ts tests/masked-hero-reveal.test.ts";
const DESKTOP_NATIVE_COMMAND = "sudo apt-get update && sudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev";
const REPORT_PATH = "target/render-baseline-linux.json";
const ABSOLUTE_REPORT_PATH = "${{ github.workspace }}/target/render-baseline-linux.json";
const FOUNDATION_CONDITION = "${{ always() }}";
const OPENSPEC_COMMAND =
  "bun --config=/dev/null --no-env-file run scripts/run-ci-policy.ts --attest-github-output";
const OPENSPEC_TASK_COMMAND = `bun --config=bunfig.toml --no-env-file run scripts/normalize-openspec-workflows.ts --check &&
bun --config=bunfig.toml --no-env-file test scripts/ci-duration.test.ts scripts/validate-ci-gates.test.ts scripts/run-ci-policy.test.ts scripts/run-ci-policy.integration.test.ts &&
bun --config=bunfig.toml --no-env-file x @fission-ai/openspec@1.5.0 validate --all --strict --no-interactive &&
bun --config=bunfig.toml --no-env-file run scripts/validate-ci-gates.ts`;
const OPENSPEC_TASK_INPUTS = [
  ".codex/skills/openspec-*/SKILL.md",
  "docs/spec-driven-development.md",
  "openspec/**/*",
  "scripts/normalize-openspec-workflows.ts",
  "scripts/validate-ci-gates.ts",
  "scripts/validate-ci-gates.test.ts",
  "scripts/ci-duration.ts",
  "scripts/ci-duration.test.ts",
  "scripts/run-ci-policy.ts",
  "scripts/run-ci-policy.test.ts",
  "scripts/run-ci-policy.integration.test.ts",
  "apps/agent-bridge/package.json",
  ".github/workflows/bun-ci.yml",
  ".github/workflows/rules-screen-full.yml",
  "bunfig.toml",
  ".prototools",
  "moon.*",
  ".moon/*",
  ".moon/tasks/**/*",
] as const;
const MOON_CONFIG_EXTENSIONS = [".hcl", ".json", ".jsonc", ".pkl", ".toml", ".yaml", ".yml"];
const PROTO_CONFIG = `# proto pins tool versions workspace-wide.
# Every developer and CI machine gets the exact same versions automatically.
moon = "2.3.3"
bun  = "1.4.0"
rust = "1.97.0"`;
const BUN_CONFIG = `[install]
minimumReleaseAge = 604800 # 7d`;
const FORBIDDEN_GOLDEN_MODES = [
  "OPENCUT_UPDATE_GOLDENS",
  "OPENCUT_CAPTURE_GOLDENS_TO",
] as const;

const NATIVE_PARITY_COMMAND = `mkdir -p "$(dirname "$OPENCUT_GOLDEN_REPORT_PATH")"
cargo test --release -p opencut-editor-core --lib renderer::golden::native_golden_render_conformance -- --exact --nocapture
cargo test -p opencut-editor-core --lib renderer::golden::audio_bus_dsp::native_audio_bus_dsp_gain_balance_eq_overlap_compression_and_nested_master_conformance -- --exact --nocapture
cargo test -p opencut-editor-core --lib renderer::golden::audio_bus_ducking::native_narration_bus_ducking_attack_release_routing_and_component_conformance -- --exact --nocapture
cargo test -p opencut-editor-core --lib renderer::golden::audio_analysis::native_audio_analysis_original_pcm_statistics_loudness_warm_routes_components_and_resources -- --exact --nocapture
cargo test -p opencut-editor-core --lib renderer::golden::master_normalization::native_two_pass_master_normalization_targets_ranges_drafts_and_failure_conformance -- --exact --nocapture
cargo test -p opencut-editor-core --lib renderer::golden::narration_fixture::native_narration_cues_presets_events_ducking_and_normalized_preview_export -- --exact --nocapture
cargo test -p opencut-headless native_render_lifecycle_survives_edit_undo_redo_reopen_and_isolates_drafts -- --exact
cargo test -p opencut-editor-core --test transform2d
cargo test -p opencut-editor-core --test animation_channels
cargo test -p opencut-editor-core --test font_resolution
cargo test -p opencut-editor-core --test track_mattes_native -- --nocapture
cargo build -p opencut-headless
OPENCUT_HEADLESS_PATH="$GITHUB_WORKSPACE/target/debug/opencut-headless" bun run --cwd apps/agent-bridge tests/channel-packs-workflow.ts
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/track-matte-native.test.ts
cargo test -p opencut-editor-core --test blend_modes_native -- --nocapture
cargo build -p opencut-headless
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/blend-mode-native.test.ts
cargo test -p opencut-editor-core --test ordered_effects_native -- --nocapture
cargo build -p opencut-headless
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/ordered-effect-native.test.ts
cargo test -p opencut-editor-core --test parameterized_effects_native -- --nocapture
cargo build -p opencut-headless
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/parameterized-effect-native.test.ts
cargo test -p opencut-editor-core --test group_compositing_native -- --nocapture
cargo build -p opencut-headless
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/group-compositing-native.test.ts
cargo test -p opencut-editor-core --test masked_hero_reveal_native -- --nocapture
cargo build -p opencut-headless
cargo test -p opencut-headless --test masked_hero_reveal_native -- --nocapture
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/masked-hero-reveal-native.test.ts`;

const NATIVE_CACHE_COMMAND = `cargo test -p opencut-editor-core --lib raster_cach
cargo test -p opencut-headless --features raster-cache-test-hooks --test render_worker
cargo build -p opencut-headless --features raster-cache-test-hooks
bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/render-worker-native.test.ts
cargo build -p opencut-headless
cargo test -p opencut-headless`;

const RULES_SCREEN_COMMAND = `set -euo pipefail
cargo test --release -p opencut-editor-core --lib -- --list | grep -Fx 'renderer::golden::rules_screen::native_rules_screen_resolution_conformance: test'
cargo test --release -p opencut-editor-core --lib renderer::golden::rules_screen::native_rules_screen_resolution_conformance -- --exact --nocapture`;

const FOUNDATION_COMMAND = `echo "OpenSpec validation: $OPENSPEC_RESULT"
echo "OpenSpec policy attested: $OPENSPEC_POLICY_VALIDATED"
echo "Contract parity: $CONTRACT_PARITY_RESULT"
echo "Render parity: $RENDER_PARITY_RESULT"
echo "Rules-screen parity: $RULES_SCREEN_PARITY_RESULT"
echo "Correctness: $CORRECTNESS_RESULT"
echo "Packaged smoke: $PACKAGED_SMOKE_RESULT"
if [ "$OPENSPEC_RESULT" != "success" ] || [ "$OPENSPEC_POLICY_VALIDATED" != "true" ] || [ "$CONTRACT_PARITY_RESULT" != "success" ] || [ "$RENDER_PARITY_RESULT" != "success" ] || [ "$RULES_SCREEN_PARITY_RESULT" != "success" ] || [ "$CORRECTNESS_RESULT" != "success" ] || [ "$PACKAGED_SMOKE_RESULT" != "success" ]; then
  echo "Foundation parity requires attested policy validation and every required job to succeed." >&2
  exit 1
fi`;
const DURATION_COMMAND = "bun --config=/dev/null --no-env-file run scripts/ci-duration.ts";
const DURATION_ENVIRONMENT: UnknownRecord = {
  GH_TOKEN: "${{ github.token }}",
  GITHUB_REPOSITORY: "${{ github.repository }}",
  GITHUB_RUN_ID: "${{ github.run_id }}",
};
const DURATION_EXCEPTION_FIELDS = [
  "CI_DURATION_OWNER",
  "CI_DURATION_REASON",
  "CI_DURATION_BASELINE_MINUTES",
  "CI_DURATION_EVIDENCE_URL",
  "CI_DURATION_EXPIRES_ON",
  "CI_DURATION_CAP_MINUTES",
] as const;

function requireTimeout(job: UnknownRecord, label: string, expected: number): void {
  if (job["timeout-minutes"] !== expected) {
    throw new Error(`${label}.timeout-minutes must be ${expected}`);
  }
}

type UnknownRecord = Record<string, unknown>;

export interface MoonConfigurationSource {
  path: string;
  source: string;
}

export interface MoonPolicySources {
  bun: string;
  project: string;
  workspace: string;
  toolchains: string;
  proto: string;
  bridgePackage: string;
  globalTasks: readonly MoonConfigurationSource[];
  unexpectedConfigurations: readonly string[];
  activeChanges: readonly string[];
}

function record(value: unknown, label: string): UnknownRecord {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`${label} must be an object`);
  }
  return value as UnknownRecord;
}

function steps(job: UnknownRecord, label: string): UnknownRecord[] {
  const value = job.steps;
  if (!Array.isArray(value)) {
    throw new Error(`${label}.steps must be an array`);
  }
  return value.map((step, index) => record(step, `${label}.steps[${index}]`));
}

function requiredJob(jobs: UnknownRecord, id: string): UnknownRecord {
  if (!(id in jobs)) {
    throw new Error(`workflow must define jobs.${id}`);
  }
  return record(jobs[id], `jobs.${id}`);
}

function requiredStep(
  jobSteps: UnknownRecord[],
  name: string,
  label: string
): { step: UnknownRecord; index: number } {
  const index = jobSteps.findIndex((step) => step.name === name);
  if (index === -1) {
    throw new Error(`${label} must define step ${JSON.stringify(name)}`);
  }
  return { step: jobSteps[index]!, index };
}

function requireExactKeys(
  value: UnknownRecord,
  expectedKeys: string[],
  label: string
): void {
  const actualKeys = Object.keys(value).sort();
  const sortedExpectedKeys = [...expectedKeys].sort();
  if (
    actualKeys.length !== sortedExpectedKeys.length ||
    actualKeys.some((key, index) => key !== sortedExpectedKeys[index])
  ) {
    throw new Error(`${label} must contain exactly the approved properties`);
  }
}

function requireAllowedKeys(
  value: UnknownRecord,
  allowedKeys: readonly string[],
  label: string
): void {
  const unexpected = Object.keys(value).filter((key) => !allowedKeys.includes(key));
  if (unexpected.length > 0) {
    throw new Error(`${label} contains unapproved properties: ${unexpected.sort().join(", ")}`);
  }
}

function requireExactStepSequence(
  jobSteps: UnknownRecord[],
  expectedNames: Array<string | undefined>,
  label: string
): void {
  if (jobSteps.length !== expectedNames.length) {
    throw new Error(`${label} must contain exactly its approved step sequence`);
  }
  expectedNames.forEach((expectedName, index) => {
    if (jobSteps[index]!.name !== expectedName) {
      throw new Error(`${label}.steps[${index}] must be ${JSON.stringify(expectedName)}`);
    }
  });
}

function requireExactStringArray(
  value: unknown,
  expected: readonly string[],
  label: string
): void {
  if (
    !Array.isArray(value) ||
    value.length !== expected.length ||
    value.some((item, index) => item !== expected[index])
  ) {
    throw new Error(`${label} must contain exactly the approved ordered values`);
  }
}

function normalizedCommand(value: unknown): string {
  return typeof value === "string" ? value.replaceAll("\r\n", "\n").trim() : "";
}

function requireExactCommand(step: UnknownRecord, expected: string, label: string): void {
  if (normalizedCommand(step.run) !== expected) {
    throw new Error(`${label} must use the exact fail-closed command body`);
  }
}

function rejectIgnoredFailures(value: UnknownRecord, label: string): void {
  const setting = value["continue-on-error"];
  if (setting !== undefined && setting !== false) {
    throw new Error(`${label} must not ignore failures with continue-on-error`);
  }
}

function rejectGoldenModeEnvironment(value: unknown, label: string): void {
  if (value === undefined) {
    return;
  }
  const environment = record(value, label);
  for (const key of FORBIDDEN_GOLDEN_MODES) {
    if (key in environment) {
      throw new Error(`${label} must not declare verification-bypassing ${key}`);
    }
  }
}

function rejectInheritedEnvironment(value: unknown, label: string): void {
  if (value !== undefined) {
    throw new Error(`${label} must be absent to isolate parity command execution`);
  }
}

function requireExactEnvironment(
  value: unknown,
  expected: UnknownRecord,
  label: string
): void {
  const environment = record(value, label);
  rejectGoldenModeEnvironment(environment, label);
  try {
    requireExactKeys(environment, Object.keys(expected), label);
  } catch {
    throw new Error(`${label} must contain exactly the approved environment keys`);
  }
  for (const [key, expectedValue] of Object.entries(expected)) {
    if (String(environment[key]) !== expectedValue) {
      throw new Error(`${label} ${key} must equal ${JSON.stringify(expectedValue)}`);
    }
  }
}

function rejectRunDefaults(value: unknown, label: string): void {
  if (value === undefined) {
    return;
  }
  const defaults = record(value, label);
  if (defaults.run !== undefined) {
    throw new Error(`${label}.run must not alter parity command execution`);
  }
}

function rejectLeafContainer(job: UnknownRecord, label: string): void {
  if (job.container !== undefined) {
    throw new Error(`${label}.container must not alter the reviewed runner environment`);
  }
}

function validateCriticalStep(step: UnknownRecord, expected: string, label: string): void {
  rejectIgnoredFailures(step, label);
  if (step.if !== undefined) {
    throw new Error(`${label} must not be conditionally skipped`);
  }
  requireExactCommand(step, expected, label);
}

function requireWorkingDirectory(
  step: UnknownRecord,
  expected: string | undefined,
  label: string
): void {
  if (step["working-directory"] !== expected) {
    throw new Error(`${label} working-directory must equal ${JSON.stringify(expected)}`);
  }
}

function validatePinnedToolchain(jobSteps: UnknownRecord[], label: string): number {
  const index = jobSteps.findIndex((step) => step.uses === "moonrepo/setup-toolchain@v0");
  if (index === -1) {
    throw new Error(`${label} must configure the pinned Moon toolchain`);
  }
  const step = jobSteps[index]!;
  rejectIgnoredFailures(step, `${label} toolchain step`);
  if (step.if !== undefined) {
    throw new Error(`${label} toolchain step must not be conditionally skipped`);
  }
  requireExactKeys(step, ["name", "uses", "with"], `${label} toolchain step`);
  const options = record(step.with, `${label} toolchain with`);
  requireExactKeys(options, ["auto-install", "auto-setup"], `${label} toolchain with`);
  if (options["auto-install"] !== true || options["auto-setup"] !== true) {
    throw new Error(`${label} must configure the pinned Moon toolchain`);
  }
  return index;
}

function validateRustCache(step: UnknownRecord, label: string): void {
  rejectIgnoredFailures(step, label);
  if (step.if !== undefined || step.uses !== RUST_CACHE_ACTION) {
    throw new Error(`${label} must use the unconditional pinned Rust cache action`);
  }
  requireExactKeys(step, ["name", "uses", "with"], label);
  const options = record(step.with, `${label} with`);
  requireExactKeys(options, ["save-if"], `${label} with`);
  if (options["save-if"] !== RUST_CACHE_SAVE_CONDITION) {
    throw new Error(`${label} must save only from the default branch`);
  }
}

function validateNextestInstall(step: UnknownRecord, label: string): void {
  rejectIgnoredFailures(step, label);
  if (step.if !== undefined || step.uses !== NEXTEST_INSTALL_ACTION) {
    throw new Error(`${label} must use the unconditional pinned installer action`);
  }
  requireExactKeys(step, ["name", "uses", "with"], label);
  const options = record(step.with, `${label} with`);
  requireExactKeys(options, ["tool"], `${label} with`);
  if (options.tool !== NEXTEST_TOOL) {
    throw new Error(`${label} must install exactly ${NEXTEST_TOOL}`);
  }
}

function validateCheckout(step: UnknownRecord, label: string): void {
  rejectIgnoredFailures(step, label);
  if (step.if !== undefined || step.uses !== "actions/checkout@v4") {
    throw new Error(`${label} must use the unconditional pinned checkout action`);
  }
  requireExactKeys(step, ["uses"], label);
}

function validateBootstrapBun(step: UnknownRecord): void {
  rejectIgnoredFailures(step, "openspec bootstrap Bun step");
  if (step.if !== undefined || step.uses !== "oven-sh/setup-bun@v2") {
    throw new Error("openspec bootstrap Bun step must use the unconditional pinned setup action");
  }
  requireExactKeys(step, ["name", "uses", "with"], "openspec bootstrap Bun step");
  const options = record(step.with, "openspec bootstrap Bun with");
  requireExactKeys(options, ["bun-version"], "openspec bootstrap Bun with");
  if (options["bun-version"] !== "1.4.0") {
    throw new Error('openspec bootstrap Bun version must equal "1.4.0"');
  }
}

function validateBootstrapMoon(step: UnknownRecord): void {
  rejectIgnoredFailures(step, "openspec bootstrap Moon step");
  if (step.if !== undefined || step.uses !== "moonrepo/setup-toolchain@v0") {
    throw new Error("openspec bootstrap Moon step must use the unconditional pinned setup action");
  }
  requireExactKeys(step, ["name", "uses", "with"], "openspec bootstrap Moon step");
  const options = record(step.with, "openspec bootstrap Moon with");
  requireExactKeys(
    options,
    ["auto-install", "auto-setup", "cache", "moon-version"],
    "openspec bootstrap Moon with"
  );
  if (
    options["auto-install"] !== false ||
    options["auto-setup"] !== false ||
    options.cache !== false ||
    options["moon-version"] !== "2.3.3"
  ) {
    throw new Error("openspec bootstrap Moon must use the exact isolated setup options");
  }
}

function validateOpenSpecJob(job: UnknownRecord): void {
  if (job.name !== "OpenSpec validation") {
    throw new Error("jobs.openspec.name must be OpenSpec validation");
  }
  if (job["runs-on"] !== LINUX_RUNNER) {
    throw new Error(`jobs.openspec.runs-on must be ${LINUX_RUNNER}`);
  }
  rejectIgnoredFailures(job, "jobs.openspec");
  rejectInheritedEnvironment(job.env, "jobs.openspec.env");
  rejectRunDefaults(job.defaults, "jobs.openspec.defaults");
  rejectLeafContainer(job, "jobs.openspec");
  requireTimeout(job, "jobs.openspec", 135);
  if (job.if !== undefined) {
    throw new Error("jobs.openspec must not be conditionally skipped");
  }
  requireExactKeys(job, ["name", "outputs", "runs-on", "steps", "timeout-minutes"], "jobs.openspec");
  const outputs = record(job.outputs, "jobs.openspec.outputs");
  requireExactKeys(outputs, ["policy_validated"], "jobs.openspec.outputs");
  if (outputs.policy_validated !== "${{ steps.policy.outputs.validated }}") {
    throw new Error("jobs.openspec policy_validated must expose the policy step attestation");
  }

  const jobSteps = steps(job, "jobs.openspec");
  requireExactStepSequence(
    jobSteps,
    [
      "Setup bootstrap Bun",
      "Setup bootstrap Moon",
      undefined,
      "Validate living specs and active changes",
    ],
    "openspec"
  );

  validateBootstrapBun(jobSteps[0]!);
  validateBootstrapMoon(jobSteps[1]!);
  const checkout = jobSteps[2]!;
  rejectIgnoredFailures(checkout, "openspec checkout step");
  if (checkout.if !== undefined || checkout.uses !== "actions/checkout@v4") {
    throw new Error("openspec checkout step must use the unconditional pinned checkout action");
  }
  requireExactKeys(checkout, ["uses", "with"], "openspec checkout step");
  const checkoutOptions = record(checkout.with, "openspec checkout with");
  requireExactKeys(checkoutOptions, ["fetch-depth"], "openspec checkout with");
  if (checkoutOptions["fetch-depth"] !== 0) {
    throw new Error("openspec checkout fetch-depth must equal 0");
  }

  const validation = requiredStep(
    jobSteps,
    "Validate living specs and active changes",
    "openspec"
  );
  validateCriticalStep(validation.step, OPENSPEC_COMMAND, "openspec validation step");
  requireWorkingDirectory(validation.step, undefined, "openspec validation step");
  requireExactKeys(validation.step, ["id", "name", "run"], "openspec validation step");
  if (validation.step.id !== "policy") {
    throw new Error('openspec validation step id must equal "policy"');
  }
}

export function validateOpenSpecTask(source: string): void {
  const config = record(Bun.YAML.parse(source), "moon config");
  requireExactKeys(config, ["$schema", "tasks", "workspace"], "root moon config");
  if (config.$schema !== "https://moonrepo.dev/schemas/project.json") {
    throw new Error("root moon config must use the pinned project schema");
  }
  const projectWorkspace = record(config.workspace, "root moon config workspace");
  requireExactKeys(projectWorkspace, ["inheritedTasks"], "root moon config workspace");
  const inheritedTasks = record(
    projectWorkspace.inheritedTasks,
    "root moon config inheritedTasks"
  );
  requireExactKeys(inheritedTasks, ["include"], "root moon config inheritedTasks");
  requireExactStringArray(
    inheritedTasks.include,
    [],
    "root moon config inheritedTasks.include"
  );
  const tasks = record(config.tasks, "moon config tasks");
  if (!("openspec-validate" in tasks)) {
    throw new Error("moon config must define tasks.openspec-validate");
  }
  const task = record(tasks["openspec-validate"], "tasks.openspec-validate");
  requireExactKeys(task, ["inputs", "options", "script"], "openspec-validate task");
  if (normalizedCommand(task.script) !== OPENSPEC_TASK_COMMAND) {
    throw new Error("openspec-validate task must use the exact fail-closed command sequence");
  }
  requireExactStringArray(task.inputs, OPENSPEC_TASK_INPUTS, "openspec-validate task inputs");
  const options = record(task.options, "openspec-validate task options");
  requireExactKeys(options, ["cache"], "openspec-validate task options");
  if (options.cache !== false) {
    throw new Error("openspec-validate task cache must remain disabled");
  }
}

function validateMoonWorkspace(source: string): void {
  const config = record(Bun.YAML.parse(source), "moon workspace config");
  requireExactKeys(
    config,
    ["$schema", "defaultProject", "projects", "vcs"],
    "moon workspace config"
  );
  if (config.$schema !== "https://moonrepo.dev/schemas/workspace.json") {
    throw new Error("moon workspace config must use the pinned workspace schema");
  }
  if (config.defaultProject !== "root") {
    throw new Error('moon workspace defaultProject must equal "root"');
  }
  const vcs = record(config.vcs, "moon workspace vcs");
  requireExactKeys(vcs, ["defaultBranch"], "moon workspace vcs");
  if (vcs.defaultBranch !== "main") {
    throw new Error('moon workspace default branch must equal "main"');
  }
  const projects = record(config.projects, "moon workspace projects");
  requireExactKeys(projects, ["globs", "sources"], "moon workspace projects");
  requireExactStringArray(
    projects.globs,
    ["apps/*", "crates/*"],
    "moon workspace project globs"
  );
  const sources = record(projects.sources, "moon workspace project sources");
  requireExactKeys(sources, ["root"], "moon workspace project sources");
  if (sources.root !== ".") {
    throw new Error('moon workspace root source must equal "."');
  }
}

function validateMoonToolchains(source: string): void {
  const config = record(Bun.YAML.parse(source), "moon toolchains config");
  requireExactKeys(
    config,
    ["$schema", "bun", "javascript", "rust"],
    "moon toolchains config"
  );
  if (config.$schema !== "https://moonrepo.dev/schemas/toolchains.json") {
    throw new Error("moon toolchains config must use the pinned toolchains schema");
  }
  const javascript = record(config.javascript, "moon javascript toolchain");
  requireExactKeys(javascript, ["packageManager"], "moon javascript toolchain");
  if (javascript.packageManager !== "bun") {
    throw new Error('moon javascript package manager must equal "bun"');
  }
  const bun = record(config.bun, "moon bun toolchain");
  requireExactKeys(bun, ["version"], "moon bun toolchain");
  if (bun.version !== "1.4.0") {
    throw new Error('moon bun version must equal "1.4.0"');
  }
  const rust = record(config.rust, "moon rust toolchain");
  requireExactKeys(rust, [], "moon rust toolchain");
}

function validateProtoConfiguration(source: string): void {
  if (normalizedCommand(source) !== PROTO_CONFIG) {
    throw new Error(".prototools must contain exactly the approved tool versions");
  }
}

function validateBunConfiguration(source: string): void {
  if (normalizedCommand(source) !== BUN_CONFIG) {
    throw new Error("bunfig.toml must contain exactly the approved Bun configuration");
  }
}

function validateGlobalTaskConfigurations(
  configurations: readonly MoonConfigurationSource[]
): void {
  const seen = new Set<string>();
  for (const configuration of configurations) {
    const path = configuration.path.replaceAll("\\", "/");
    if (!path.startsWith(`${DEFAULT_MOON_TASKS_DIRECTORY}/`)) {
      throw new Error(`global Moon task config path is outside ${DEFAULT_MOON_TASKS_DIRECTORY}`);
    }
    if (seen.has(path)) {
      throw new Error(`global Moon task config path is duplicated: ${path}`);
    }
    seen.add(path);
    if (![".yml", ".yaml"].includes(extname(path).toLowerCase())) {
      throw new Error(`unsupported global Moon task config must not affect policy execution: ${path}`);
    }
    const config = record(Bun.YAML.parse(configuration.source), `global Moon task config ${path}`);
    if ("env" in config) {
      throw new Error(`global Moon task config ${path} must not declare inherited env`);
    }
    if ("extends" in config) {
      throw new Error(`global Moon task config ${path} must not extend another config`);
    }
    requireAllowedKeys(config, ["$schema", "tasks"], `global Moon task config ${path}`);
  }
}

function validateBridgeContractCommand(source: string): void {
  let parsed: unknown;
  try { parsed=JSON.parse(source); } catch { throw new Error("required bridge package must contain valid JSON"); }
  const scripts=record(record(parsed,"bridge package").scripts,"bridge package scripts");
  if (scripts["contracts:check"] !== CONTRACTS_COMMAND) {
    throw new Error("bridge package contracts:check must retain the exact complete canonical command including desktop parity");
  }
}

export function validateMoonPolicyBoundary(sources: MoonPolicySources): void {
  if (sources.activeChanges.length > 0) {
    throw new Error(
      `unarchived OpenSpec changes block merge readiness: ${[...sources.activeChanges]
        .sort()
        .join(", ")}`
    );
  }
  if (sources.unexpectedConfigurations.length > 0) {
    throw new Error(
      `unexpected Moon configuration may alter policy execution: ${[
        ...sources.unexpectedConfigurations,
      ]
        .sort()
        .join(", ")}`
    );
  }
  validateBridgeContractCommand(sources.bridgePackage);
  validateBunConfiguration(sources.bun);
  validateOpenSpecTask(sources.project);
  validateMoonWorkspace(sources.workspace);
  validateMoonToolchains(sources.toolchains);
  validateProtoConfiguration(sources.proto);
  validateGlobalTaskConfigurations(sources.globalTasks);
}

export function discoverActiveOpenSpecChanges(
  changesDirectory = DEFAULT_OPENSPEC_CHANGES_DIRECTORY
): string[] {
  if (!existsSync(changesDirectory)) {
    throw new Error(`OpenSpec changes root is missing: ${changesDirectory}`);
  }
  const changesMetadata = lstatSync(changesDirectory);
  if (!changesMetadata.isDirectory() || changesMetadata.isSymbolicLink()) {
    throw new Error(`OpenSpec changes root must be an ordinary directory: ${changesDirectory}`);
  }
  const archivePath = join(changesDirectory, OPENSPEC_ARCHIVE_DIRECTORY);
  if (!existsSync(archivePath)) {
    throw new Error(`OpenSpec archive directory is missing: ${archivePath}`);
  }
  const archiveMetadata = lstatSync(archivePath);
  if (!archiveMetadata.isDirectory() || archiveMetadata.isSymbolicLink()) {
    throw new Error(`OpenSpec archive must be an ordinary directory: ${archivePath}`);
  }
  return readdirSync(changesDirectory, { withFileTypes: true })
    .filter((entry) => entry.name !== OPENSPEC_ARCHIVE_DIRECTORY)
    .map((entry) => entry.name)
    .sort((left, right) => left.localeCompare(right));
}

function validateContractJob(job: UnknownRecord): void {
  if (job.name !== "Contract parity") {
    throw new Error("jobs.contract-parity.name must be Contract parity");
  }
  if (job["runs-on"] !== LINUX_RUNNER) {
    throw new Error(`jobs.contract-parity.runs-on must be ${LINUX_RUNNER}`);
  }
  rejectIgnoredFailures(job, "jobs.contract-parity");
  rejectInheritedEnvironment(job.env, "jobs.contract-parity.env");
  rejectRunDefaults(job.defaults, "jobs.contract-parity.defaults");
  rejectLeafContainer(job, "jobs.contract-parity");
  requireTimeout(job, "jobs.contract-parity", 135);
  const jobSteps = steps(job, "jobs.contract-parity");
  requireExactStepSequence(
    jobSteps,
    [
      undefined,
      "Install desktop native dependencies",
      "Setup pinned toolchain",
      "Restore Rust build cache",
      "Install JavaScript dependencies",
      "Cross-language contract parity",
    ],
    "contract-parity"
  );
  validateCheckout(jobSteps[0]!, "contract-parity checkout step");
  const native = requiredStep(jobSteps, "Install desktop native dependencies", "contract-parity");
  validateCriticalStep(native.step, DESKTOP_NATIVE_COMMAND, "contract-parity desktop native prerequisites");
  requireExactKeys(native.step, ["name", "run"], "contract-parity desktop native prerequisites");
  const toolchainIndex = validatePinnedToolchain(jobSteps, "contract-parity");
  validateRustCache(jobSteps[toolchainIndex + 1]!, "contract-parity Rust cache step");
  const install = requiredStep(jobSteps, "Install JavaScript dependencies", "contract-parity");
  const parity = requiredStep(jobSteps, "Cross-language contract parity", "contract-parity");
  validateCriticalStep(install.step, "bun install --frozen-lockfile", "contract-parity install step");
  validateCriticalStep(parity.step, "bun run contracts:check", "contract-parity command step");
  requireWorkingDirectory(install.step, AGENT_BRIDGE_DIRECTORY, "contract-parity install step");
  requireWorkingDirectory(parity.step, AGENT_BRIDGE_DIRECTORY, "contract-parity command step");
  requireExactKeys(
    install.step,
    ["name", "run", "working-directory"],
    "contract-parity install step"
  );
  requireExactKeys(
    parity.step,
    ["name", "run", "working-directory"],
    "contract-parity command step"
  );
  if (!(toolchainIndex < install.index && install.index < parity.index)) {
    throw new Error("contract-parity setup and command steps must remain ordered");
  }
}

function validateRenderJob(job: UnknownRecord): void {
  if (job.name !== "Render parity") {
    throw new Error("jobs.render-parity.name must be Render parity");
  }
  if (job["runs-on"] !== LINUX_RUNNER) {
    throw new Error(`jobs.render-parity.runs-on must be ${LINUX_RUNNER}`);
  }
  rejectIgnoredFailures(job, "jobs.render-parity");
  rejectGoldenModeEnvironment(job.env, "jobs.render-parity.env");
  rejectInheritedEnvironment(job.env, "jobs.render-parity.env");
  rejectRunDefaults(job.defaults, "jobs.render-parity.defaults");
  rejectLeafContainer(job, "jobs.render-parity");
  requireTimeout(job, "jobs.render-parity", 135);
  const jobSteps = steps(job, "jobs.render-parity");
  requireExactStepSequence(
    jobSteps,
    [
      undefined,
      "Install deterministic rendering dependencies",
      "Setup pinned toolchain",
      "Restore Rust build cache",
      "Install render bridge dependencies",
      "Native audiovisual and lifecycle parity",
      "Native raster-cache parity",
      "Validate Linux render baseline schema",
      "Upload report-only Linux render baseline",
    ],
    "render-parity"
  );
  validateCheckout(jobSteps[0]!, "render-parity checkout step");
  const dependencies = requiredStep(
    jobSteps,
    "Install deterministic rendering dependencies",
    "render-parity"
  );
  const toolchainIndex = validatePinnedToolchain(jobSteps, "render-parity");
  validateRustCache(jobSteps[toolchainIndex + 1]!, "render-parity Rust cache step");
  const install = requiredStep(jobSteps, "Install render bridge dependencies", "render-parity");
  const cache = requiredStep(jobSteps, "Native raster-cache parity", "render-parity");
  const native = requiredStep(jobSteps, "Native audiovisual and lifecycle parity", "render-parity");
  const validation = requiredStep(jobSteps, "Validate Linux render baseline schema", "render-parity");
  const upload = requiredStep(jobSteps, "Upload report-only Linux render baseline", "render-parity");

  validateCriticalStep(
    dependencies.step,
    "sudo apt-get update && sudo apt-get install -y ffmpeg fonts-dejavu-core",
    "render-parity dependency step"
  );
  validateCriticalStep(native.step, NATIVE_PARITY_COMMAND, "render-parity native step");
  validateCriticalStep(install.step, "bun install --frozen-lockfile", "render-parity install step");
  requireWorkingDirectory(install.step, AGENT_BRIDGE_DIRECTORY, "render-parity install step");
  requireExactKeys(
    install.step,
    ["name", "run", "working-directory"],
    "render-parity install step"
  );
  validateCriticalStep(cache.step, NATIVE_CACHE_COMMAND, "render-parity cache step");
  requireExactKeys(cache.step, ["env", "name", "run"], "render-parity cache step");
  validateCriticalStep(
    validation.step,
    "cargo test -p opencut-editor-core renderer::golden::validate_external_performance_report -- --ignored --exact",
    "render-parity report-validation step"
  );
  rejectIgnoredFailures(upload.step, "render-parity upload step");
  if (upload.step.if !== undefined || upload.step.uses !== "actions/upload-artifact@v4") {
    throw new Error("render-parity upload must be the unconditional pinned artifact step");
  }

  for (const [step, label] of [
    [dependencies.step, "render-parity dependency step"],
    [native.step, "render-parity native step"],
    [cache.step, "render-parity cache step"],
    [validation.step, "render-parity report-validation step"],
  ] as const) {
    requireWorkingDirectory(step, undefined, label);
  }
  requireExactKeys(
    dependencies.step,
    ["name", "run"],
    "render-parity dependency step"
  );
  requireExactKeys(native.step, ["env", "name", "run"], "render-parity native step");
  requireExactKeys(
    validation.step,
    ["env", "name", "run"],
    "render-parity report-validation step"
  );

  const expectedEnvironment: UnknownRecord = {
    OPENCUT_FFMPEG_PATH: "ffmpeg",
    OPENCUT_FFPROBE_PATH: "ffprobe",
    OPENCUT_ANIMATION_CHANNEL_RENDER_REQUIRED: "1",
    OPENCUT_GOLDEN_REPORT_PATH: ABSOLUTE_REPORT_PATH,
    OPENCUT_GOLDEN_REQUIRED: "1",
    OPENCUT_TEST_FONT_PATH: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
  };
  requireExactEnvironment(
    native.step.env,
    expectedEnvironment,
    "render-parity native env"
  );
  requireExactEnvironment(
    cache.step.env,
    {
      OPENCUT_FFMPEG_PATH: "ffmpeg",
      OPENCUT_FFPROBE_PATH: "ffprobe",
      OPENCUT_GOLDEN_REQUIRED: "1",
      OPENCUT_TEST_FONT_PATH: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
      OPENCUT_RASTER_CACHE_TESTS_REQUIRED: "1",
    },
    "render-parity cache env"
  );
  requireExactEnvironment(
    validation.step.env,
    { OPENCUT_GOLDEN_REPORT_PATH: ABSOLUTE_REPORT_PATH },
    "render-parity report-validation env"
  );
  const uploadOptions = record(upload.step.with, "render-parity upload with");
  requireExactKeys(upload.step, ["name", "uses", "with"], "render-parity upload step");
  requireExactKeys(uploadOptions, ["name", "path"], "render-parity upload with");
  if (uploadOptions.name !== "render-baseline-linux-v3") {
    throw new Error('render-parity upload name must equal "render-baseline-linux-v3"');
  }
  if (uploadOptions.path !== REPORT_PATH) {
    throw new Error(`render-parity upload path must equal ${JSON.stringify(REPORT_PATH)}`);
  }
  if (
    !(
      dependencies.index < toolchainIndex &&
      toolchainIndex < install.index &&
      install.index < native.index &&
      native.index < cache.index &&
      cache.index < validation.index &&
      validation.index < upload.index
    )
  ) {
    throw new Error("render-parity must validate the report before uploading it");
  }
}

function validateRulesScreenJob(job: UnknownRecord): void {
  const label = "jobs.rules-screen-parity";
  if (job.name !== "Rules-screen parity (${{ matrix.resolution }})") {
    throw new Error(`${label}.name must identify each required resolution`);
  }
  if (job["runs-on"] !== LINUX_RUNNER) {
    throw new Error(`${label}.runs-on must be ${LINUX_RUNNER}`);
  }
  rejectIgnoredFailures(job, label);
  rejectGoldenModeEnvironment(job.env, `${label}.env`);
  rejectInheritedEnvironment(job.env, `${label}.env`);
  rejectRunDefaults(job.defaults, `${label}.defaults`);
  rejectLeafContainer(job, label);
  requireTimeout(job, label, 135);
  requireExactKeys(job, ["name", "runs-on", "steps", "strategy", "timeout-minutes"], label);

  const strategy = record(job.strategy, `${label}.strategy`);
  requireExactKeys(strategy, ["fail-fast", "matrix", "max-parallel"], `${label}.strategy`);
  if (strategy["fail-fast"] !== false || strategy["max-parallel"] !== 3) {
    throw new Error(`${label}.strategy must retain bounded complete matrix execution`);
  }
  const matrix = record(strategy.matrix, `${label}.strategy.matrix`);
  requireExactKeys(matrix, ["resolution"], `${label}.strategy.matrix`);
  requireExactStringArray(
    matrix.resolution,
    ["960x540", "1280x720", "1920x1080"],
    `${label}.strategy.matrix.resolution`
  );

  const jobSteps = steps(job, label);
  requireExactStepSequence(
    jobSteps,
    [
      undefined,
      "Install deterministic rendering dependencies",
      "Setup pinned toolchain",
      "Native rules-screen resolution parity",
    ],
    "rules-screen-parity"
  );
  validateCheckout(jobSteps[0]!, "rules-screen-parity checkout step");
  const dependencies = jobSteps[1]!;
  validateCriticalStep(
    dependencies,
    "sudo apt-get update && sudo apt-get install -y ffmpeg fonts-dejavu-core",
    "rules-screen-parity dependency step"
  );
  requireExactKeys(dependencies, ["name", "run"], "rules-screen-parity dependency step");
  validatePinnedToolchain(jobSteps, "rules-screen-parity");
  const native = jobSteps[3]!;
  validateCriticalStep(native, RULES_SCREEN_COMMAND, "rules-screen-parity native step");
  requireExactKeys(native, ["env", "name", "run"], "rules-screen-parity native step");
  requireExactEnvironment(
    native.env,
    {
      OPENCUT_FFMPEG_PATH: "ffmpeg",
      OPENCUT_FFPROBE_PATH: "ffprobe",
      OPENCUT_GOLDEN_REQUIRED: "1",
      OPENCUT_TEST_FONT_PATH: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
      OPENCUT_RULES_SCREEN_RESOLUTION: "${{ matrix.resolution }}",
      OPENCUT_RULES_SCREEN_SCOPE: "pr",
    },
    "rules-screen-parity native env"
  );
  requireWorkingDirectory(dependencies, undefined, "rules-screen-parity dependency step");
  requireWorkingDirectory(native, undefined, "rules-screen-parity native step");
}

function validateCorrectnessJob(job: UnknownRecord): void {
  const label = "jobs.correctness";
  requireTimeout(job, label, 135);
  rejectIgnoredFailures(job, label);
  rejectInheritedEnvironment(job.env, `${label}.env`);
  rejectRunDefaults(job.defaults, `${label}.defaults`);
  rejectLeafContainer(job, label);
  requireExactKeys(job, ["name", "runs-on", "steps", "strategy", "timeout-minutes"], label);
  if (job.name !== "Correctness (${{ matrix.os }})" || job["runs-on"] !== "${{ matrix.os }}") {
    throw new Error(`${label} must retain the three-platform matrix identity`);
  }
  const strategy = record(job.strategy, `${label}.strategy`);
  requireExactKeys(strategy, ["fail-fast", "matrix"], `${label}.strategy`);
  if (strategy["fail-fast"] !== false) throw new Error(`${label} must collect every platform result`);
  const matrix = record(strategy.matrix, `${label}.strategy.matrix`);
  requireExactKeys(matrix, ["os"], `${label}.strategy.matrix`);
  requireExactStringArray(
    matrix.os,
    [LINUX_RUNNER, "windows-latest", "macos-latest"],
    `${label}.strategy.matrix.os`
  );
  const jobSteps = steps(job, label);
  requireExactStepSequence(
    jobSteps,
    [undefined, undefined, "Install Linux desktop dependencies", "Setup pinned toolchain", "Restore Rust build cache", "Install JavaScript dependencies", "Rust formatting", "Strict workspace Clippy", "Install cargo-nextest", "Rust tests", "Rust doctests", "TypeScript typecheck", "TypeScript lint", "Hermetic TypeScript unit tests", "Minimal Python worker tests"],
    label
  );
  validateCheckout(jobSteps[0]!, `${label} checkout`);
  const python = jobSteps[1]!;
  requireExactKeys(python, ["uses", "with"], `${label} Python setup`);
  if (python.uses !== "actions/setup-python@v5") throw new Error(`${label} Python setup must be pinned`);
  requireExactEnvironment(python.with, { "python-version": "3.11" }, `${label} Python setup with`);
  const linux = jobSteps[2]!;
  requireExactKeys(linux, ["name", "if", "run"], `${label} Linux dependencies`);
  if (linux.if !== "runner.os == 'Linux'") throw new Error(`${label} Linux dependency condition changed`);
  requireExactCommand(linux, "sudo apt-get update\nsudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev", `${label} Linux dependencies`);
  validatePinnedToolchain(jobSteps, label);
  validateRustCache(jobSteps[4]!, `${label} Rust cache step`);
  validateNextestInstall(jobSteps[8]!, `${label} cargo-nextest install step`);
  const commands: readonly [number, string, string | undefined][] = [
    [5, "bun install --frozen-lockfile", AGENT_BRIDGE_DIRECTORY],
    [6, "cargo fmt --check --all", undefined],
    [7, "cargo clippy --workspace --all-targets -- -D warnings", undefined],
    [9, "cargo nextest run --workspace --no-fail-fast", undefined],
    [10, "cargo test --workspace --doc", undefined],
    [11, "bun run typecheck", AGENT_BRIDGE_DIRECTORY],
    [12, "bun run lint", AGENT_BRIDGE_DIRECTORY],
    [13, "bun run test", AGENT_BRIDGE_DIRECTORY],
    [14, "bun run apps/agent-bridge/scripts/run-python-tests.ts", undefined],
  ];
  for (const [index, command, directory] of commands) {
    const step = jobSteps[index]!;
    rejectIgnoredFailures(step, `${label}.steps[${index}]`);
    if (step.if !== undefined) throw new Error(`${label}.steps[${index}] must not be skipped`);
    requireExactKeys(step, directory ? ["name", "run", "working-directory"] : ["name", "run"], `${label}.steps[${index}]`);
    requireExactCommand(step, command, `${label}.steps[${index}]`);
    requireWorkingDirectory(step, directory, `${label}.steps[${index}]`);
  }
}

function validatePackagedSmokeJob(job: UnknownRecord): void {
  const label = "jobs.packaged-smoke";
  requireTimeout(job, label, 135);
  rejectIgnoredFailures(job, label);
  rejectInheritedEnvironment(job.env, `${label}.env`);
  rejectRunDefaults(job.defaults, `${label}.defaults`);
  rejectLeafContainer(job, label);
  requireExactKeys(job, ["name", "runs-on", "steps", "timeout-minutes"], label);
  if (job.name !== "Packaged fake-provider integration and smoke" || job["runs-on"] !== LINUX_RUNNER) {
    throw new Error(`${label} must retain packaged smoke identity`);
  }
  const jobSteps = steps(job, label);
  requireExactStepSequence(
    jobSteps,
    [undefined, "Setup pinned toolchain", "Install JavaScript dependencies", "Build debug headless", "Fake-provider MCP integration", "Isolated packaged smoke"],
    label
  );
  validateCheckout(jobSteps[0]!, `${label} checkout`);
  validatePinnedToolchain(jobSteps, label);
  const commands: readonly [number, string, string | undefined][] = [
    [2, "bun install --frozen-lockfile", AGENT_BRIDGE_DIRECTORY],
    [3, "cargo build -p opencut-headless", undefined],
    [4, "bun run test:integration", AGENT_BRIDGE_DIRECTORY],
    [5, "bun run test:smoke", AGENT_BRIDGE_DIRECTORY],
  ];
  for (const [index, command, directory] of commands) {
    const step = jobSteps[index]!;
    rejectIgnoredFailures(step, `${label}.steps[${index}]`);
    if (step.if !== undefined) throw new Error(`${label}.steps[${index}] must not be skipped`);
    requireExactKeys(step, directory ? ["name", "run", "working-directory"] : ["name", "run"], `${label}.steps[${index}]`);
    requireExactCommand(step, command, `${label}.steps[${index}]`);
    requireWorkingDirectory(step, directory, `${label}.steps[${index}]`);
  }
}

export function assertFoundationParityResults(
  openspecResult: string,
  contractResult: string,
  renderResult: string,
  rulesScreenResult: string,
  policyValidated: string,
  correctnessResult: string,
  packagedSmokeResult: string
): void {
  if (
    openspecResult !== "success" ||
    contractResult !== "success" ||
    renderResult !== "success" ||
    rulesScreenResult !== "success" ||
    correctnessResult !== "success" ||
    packagedSmokeResult !== "success" ||
    policyValidated !== "true"
  ) {
    throw new Error(
      `foundation parity requires success results and policy attestation; openspec=${openspecResult}, contract=${contractResult}, render=${renderResult}, rules_screen=${rulesScreenResult}, correctness=${correctnessResult}, packaged_smoke=${packagedSmokeResult}, policy_validated=${policyValidated}`
    );
  }
}

function validateFoundationJob(job: UnknownRecord): void {
  if (job.name !== "Motion-graphics foundation parity") {
    throw new Error("jobs.foundation-parity.name must be Motion-graphics foundation parity");
  }
  if (job["runs-on"] !== LINUX_RUNNER) {
    throw new Error(`jobs.foundation-parity.runs-on must be ${LINUX_RUNNER}`);
  }
  rejectIgnoredFailures(job, "jobs.foundation-parity");
  rejectInheritedEnvironment(job.env, "jobs.foundation-parity.env");
  rejectRunDefaults(job.defaults, "jobs.foundation-parity.defaults");
  rejectLeafContainer(job, "jobs.foundation-parity");
  requireTimeout(job, "jobs.foundation-parity", 10);
  requireExactKeys(
    job,
    ["name", "runs-on", "steps", "needs", "if", "timeout-minutes", "permissions"],
    "jobs.foundation-parity"
  );
  requireExactEnvironment(job.permissions, { actions: "read", contents: "read" }, "jobs.foundation-parity.permissions");
  const needs = job.needs;
  if (
    !Array.isArray(needs) ||
    needs.length !== 6 ||
    !needs.includes("openspec") ||
    !needs.includes("contract-parity") ||
    !needs.includes("render-parity") ||
    !needs.includes("rules-screen-parity") ||
    !needs.includes("correctness") ||
    !needs.includes("packaged-smoke")
  ) {
    throw new Error(
      "jobs.foundation-parity.needs must contain exactly openspec, contract-parity, render-parity, rules-screen-parity, correctness, and packaged-smoke"
    );
  }
  if (job.if !== FOUNDATION_CONDITION) {
    throw new Error(`jobs.foundation-parity.if must equal ${JSON.stringify(FOUNDATION_CONDITION)}`);
  }
  const jobSteps = steps(job, "jobs.foundation-parity");
  requireExactStepSequence(
    jobSteps,
    ["Setup duration-audit Bun", undefined, "Confirm foundation parity gates", "Enforce protected CI duration"],
    "foundation-parity"
  );
  const setup = jobSteps[0]!;
  requireExactKeys(setup, ["name", "uses", "with"], "foundation-parity Bun setup step");
  if (setup.uses !== "oven-sh/setup-bun@v2") throw new Error("foundation-parity Bun setup must be pinned");
  requireExactEnvironment(setup.with, { "bun-version": "1.4.0" }, "foundation-parity Bun setup with");
  validateCheckout(jobSteps[1]!, "foundation-parity checkout step");
  const assertion = requiredStep(jobSteps, "Confirm foundation parity gates", "foundation-parity");
  validateCriticalStep(assertion.step, FOUNDATION_COMMAND, "foundation-parity assertion step");
  requireExactKeys(
    assertion.step,
    ["name", "env", "run"],
    "foundation-parity assertion step"
  );
  const environment = record(assertion.step.env, "foundation-parity assertion env");
  try {
    requireExactKeys(
      environment,
      [
        "OPENSPEC_RESULT",
        "OPENSPEC_POLICY_VALIDATED",
        "CONTRACT_PARITY_RESULT",
        "RENDER_PARITY_RESULT",
        "RULES_SCREEN_PARITY_RESULT",
        "CORRECTNESS_RESULT",
        "PACKAGED_SMOKE_RESULT",
      ],
      "foundation-parity assertion env"
    );
  } catch {
    throw new Error(
      "foundation-parity assertion env must contain exactly the approved environment keys"
    );
  }
  if (environment.OPENSPEC_RESULT !== "${{ needs.openspec.result }}") {
    throw new Error("foundation-parity must expose the openspec result");
  }
  if (
    environment.OPENSPEC_POLICY_VALIDATED !==
    "${{ needs.openspec.outputs.policy_validated }}"
  ) {
    throw new Error("foundation-parity must expose the openspec policy attestation");
  }
  if (environment.CONTRACT_PARITY_RESULT !== "${{ needs.contract-parity.result }}") {
    throw new Error("foundation-parity must expose the contract-parity result");
  }
  if (environment.RENDER_PARITY_RESULT !== "${{ needs.render-parity.result }}") {
    throw new Error("foundation-parity must expose the render-parity result");
  }
  if (environment.RULES_SCREEN_PARITY_RESULT !== "${{ needs.rules-screen-parity.result }}") {
    throw new Error("foundation-parity must expose the rules-screen-parity result");
  }
  if (environment.CORRECTNESS_RESULT !== "${{ needs.correctness.result }}") {
    throw new Error("foundation-parity must expose the correctness result");
  }
  if (environment.PACKAGED_SMOKE_RESULT !== "${{ needs.packaged-smoke.result }}") {
    throw new Error("foundation-parity must expose the packaged-smoke result");
  }
  const audit = jobSteps[3]!;
  rejectIgnoredFailures(audit, "foundation-parity duration step");
  requireExactKeys(audit, ["name", "if", "env", "run"], "foundation-parity duration step");
  if (audit.if !== FOUNDATION_CONDITION) {
    throw new Error("foundation-parity duration step must always run");
  }
  requireExactCommand(audit, DURATION_COMMAND, "foundation-parity duration step");
  requireExactEnvironment(audit.env, DURATION_ENVIRONMENT, "foundation-parity duration env");
}

export function validateCiGates(source: string): void {
  const workflow = record(Bun.YAML.parse(source), "workflow");
  rejectGoldenModeEnvironment(workflow.env, "workflow.env");
  rejectInheritedEnvironment(workflow.env, "workflow.env");
  rejectRunDefaults(workflow.defaults, "workflow.defaults");
  const jobs = record(workflow.jobs, "workflow.jobs");
  validateOpenSpecJob(requiredJob(jobs, "openspec"));
  validateContractJob(requiredJob(jobs, "contract-parity"));
  validateRenderJob(requiredJob(jobs, "render-parity"));
  validateRulesScreenJob(requiredJob(jobs, "rules-screen-parity"));
  validateCorrectnessJob(requiredJob(jobs, "correctness"));
  validatePackagedSmokeJob(requiredJob(jobs, "packaged-smoke"));
  validateFoundationJob(requiredJob(jobs, "foundation-parity"));
  for (const key of Object.keys(DURATION_ENVIRONMENT)) {
    const declarations = source.match(new RegExp(`^\\s+${key}:`, "gm")) ?? [];
    if (declarations.length !== 1) {
      throw new Error(`duration input ${key} must be declared exactly once`);
    }
  }
  for (const key of DURATION_EXCEPTION_FIELDS) {
    const declarations = source.match(new RegExp(`^\\s+${key}:`, "gm")) ?? [];
    if (declarations.length !== 0) {
      throw new Error(`inactive duration exception ${key} must be absent`);
    }
  }
}

export function validateScheduledRulesScreen(source: string): void {
  const workflow = record(Bun.YAML.parse(source), "scheduled rules-screen workflow");
  requireExactKeys(workflow, ["name", "on", "permissions", "jobs"], "scheduled rules-screen workflow");
  if (workflow.name !== "Full 1920x1080 rules-screen parity") {
    throw new Error("scheduled rules-screen workflow name must identify full parity");
  }
  const triggers = record(workflow.on, "scheduled rules-screen triggers");
  requireExactKeys(triggers, ["schedule", "workflow_dispatch"], "scheduled rules-screen triggers");
  if (triggers.workflow_dispatch !== null) {
    throw new Error("scheduled rules-screen manual trigger must be enabled without conditions");
  }
  if (!Array.isArray(triggers.schedule) || triggers.schedule.length !== 1) {
    throw new Error("scheduled rules-screen must run weekly exactly once");
  }
  const schedule = record(triggers.schedule[0], "scheduled rules-screen schedule");
  requireExactKeys(schedule, ["cron"], "scheduled rules-screen schedule");
  if (schedule.cron !== "17 3 * * 1") {
    throw new Error("scheduled rules-screen must run Monday at 03:17 UTC");
  }
  const permissions = record(workflow.permissions, "scheduled rules-screen permissions");
  requireExactKeys(permissions, ["contents"], "scheduled rules-screen permissions");
  if (permissions.contents !== "read") {
    throw new Error("scheduled rules-screen permissions must be read-only");
  }
  const jobs = record(workflow.jobs, "scheduled rules-screen jobs");
  requireExactKeys(jobs, ["full-rules-screen-parity"], "scheduled rules-screen jobs");
  const job = record(jobs["full-rules-screen-parity"], "scheduled rules-screen job");
  requireExactKeys(job, ["name", "runs-on", "timeout-minutes", "steps"], "scheduled rules-screen job");
  if (job.name !== "Full 1920x1080 rules-screen parity" || job["runs-on"] !== LINUX_RUNNER) {
    throw new Error("scheduled rules-screen job must use reviewed identity and Linux runner");
  }
  requireTimeout(job, "scheduled rules-screen job", 240);
  const jobSteps = steps(job, "scheduled rules-screen job");
  requireExactStepSequence(
    jobSteps,
    [undefined, "Install deterministic rendering dependencies", "Setup pinned toolchain", "Native full rules-screen resolution parity"],
    "scheduled rules-screen job"
  );
  validateCheckout(jobSteps[0]!, "scheduled rules-screen checkout step");
  const dependencies = jobSteps[1]!;
  validateCriticalStep(
    dependencies,
    "sudo apt-get update && sudo apt-get install -y ffmpeg fonts-dejavu-core",
    "scheduled rules-screen dependency step"
  );
  requireExactKeys(dependencies, ["name", "run"], "scheduled rules-screen dependency step");
  validatePinnedToolchain(jobSteps, "scheduled rules-screen job");
  const native = jobSteps[3]!;
  validateCriticalStep(native, RULES_SCREEN_COMMAND, "scheduled rules-screen native step");
  requireExactKeys(native, ["name", "env", "run"], "scheduled rules-screen native step");
  requireExactEnvironment(
    native.env,
    {
      OPENCUT_FFMPEG_PATH: "ffmpeg",
      OPENCUT_FFPROBE_PATH: "ffprobe",
      OPENCUT_GOLDEN_REQUIRED: "1",
      OPENCUT_TEST_FONT_PATH: "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
      OPENCUT_RULES_SCREEN_RESOLUTION: "1920x1080",
      OPENCUT_RULES_SCREEN_SCOPE: "full",
    },
    "scheduled rules-screen native env"
  );
  requireWorkingDirectory(dependencies, undefined, "scheduled rules-screen dependency step");
  requireWorkingDirectory(native, undefined, "scheduled rules-screen native step");
}

export function validateCiPolicy(
  workflowSource: string,
  moonSources: MoonPolicySources,
  scheduledRulesScreenSource = readRequiredPolicyConfiguration(SCHEDULED_RULES_SCREEN_WORKFLOW)
): void {
  validateMoonPolicyBoundary(moonSources);
  validateCiGates(workflowSource);
  validateScheduledRulesScreen(scheduledRulesScreenSource);
}

function discoverGlobalTaskConfigurations(
  directory = DEFAULT_MOON_TASKS_DIRECTORY
): MoonConfigurationSource[] {
  if (!existsSync(directory)) {
    return [];
  }
  if (lstatSync(directory).isSymbolicLink()) {
    throw new Error(`symbolic Moon configuration paths are not allowed: ${directory}`);
  }
  const paths: string[] = [];
  const visit = (current: string): void => {
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const path = join(current, entry.name);
      if (entry.isSymbolicLink()) {
        throw new Error(`symbolic Moon configuration paths are not allowed: ${path}`);
      }
      if (entry.isDirectory()) {
        visit(path);
      } else if (entry.isFile()) {
        paths.push(path);
      } else {
        throw new Error(`unsupported Moon configuration path: ${path}`);
      }
    }
  };
  visit(directory);
  return paths
    .sort((left, right) => left.localeCompare(right))
    .map((path) => ({ path, source: readFileSync(path, "utf8") }));
}

function discoverUnexpectedMoonConfigurations(): string[] {
  const unexpected: string[] = [];
  const rootNames = readdirSync(".", { withFileTypes: true });
  for (const entry of rootNames) {
    if (
      (entry.isFile() || entry.isSymbolicLink()) &&
      (entry.name.startsWith(".prototools.") || entry.name === "prototools")
    ) {
      unexpected.push(entry.name);
    }
    if (
      (entry.isFile() || entry.isSymbolicLink()) &&
      entry.name.startsWith("moon.") &&
      entry.name !== DEFAULT_MOON_CONFIG &&
      MOON_CONFIG_EXTENSIONS.includes(extname(entry.name).toLowerCase())
    ) {
      unexpected.push(entry.name);
    }
  }
  for (const entry of readdirSync(".moon", { withFileTypes: true })) {
    if (!entry.isFile() && !entry.isSymbolicLink()) {
      continue;
    }
    const extension = extname(entry.name).toLowerCase();
    if (!MOON_CONFIG_EXTENSIONS.includes(extension)) {
      continue;
    }
    const stem = entry.name.slice(0, -extension.length);
    if (
      (stem === "workspace" && entry.name !== "workspace.yml") ||
      (stem === "toolchains" && entry.name !== "toolchains.yml") ||
      stem === "extensions" ||
      stem === "tasks"
    ) {
      unexpected.push(`.moon/${entry.name}`);
    }
  }
  return unexpected.sort((left, right) => left.localeCompare(right));
}

function readRequiredPolicyConfiguration(path: string): string {
  if (!existsSync(path)) {
    throw new Error(`required policy configuration is missing: ${path}`);
  }
  const metadata = lstatSync(path);
  if (!metadata.isFile() || metadata.isSymbolicLink()) {
    throw new Error(`required policy configuration must be a regular file: ${path}`);
  }
  return readFileSync(path, "utf8");
}

export function loadMoonPolicySources(): MoonPolicySources {
  return {
    bun: readRequiredPolicyConfiguration(DEFAULT_BUN_CONFIG),
    project: readRequiredPolicyConfiguration(DEFAULT_MOON_CONFIG),
    workspace: readRequiredPolicyConfiguration(DEFAULT_MOON_WORKSPACE_CONFIG),
    toolchains: readRequiredPolicyConfiguration(DEFAULT_MOON_TOOLCHAINS_CONFIG),
    proto: readRequiredPolicyConfiguration(DEFAULT_PROTO_CONFIG),
    bridgePackage: readRequiredPolicyConfiguration(AGENT_BRIDGE_PACKAGE),
    globalTasks: discoverGlobalTaskConfigurations(),
    unexpectedConfigurations: discoverUnexpectedMoonConfigurations(),
    activeChanges: discoverActiveOpenSpecChanges(),
  };
}

function workflowArgument(args: string[]): string {
  const index = args.indexOf("--workflow");
  if (index === -1) {
    return DEFAULT_WORKFLOW;
  }
  const value = args[index + 1];
  if (!value) {
    throw new Error("--workflow requires a path");
  }
  return value;
}

if (import.meta.main) {
  const args = Bun.argv.slice(2);
  const workflowPath = workflowArgument(args);
  try {
    if (args.includes("--attest-github-output")) {
      throw new Error("validate-ci-gates is validation-only and must not emit attestations");
    }
    validateCiPolicy(await Bun.file(workflowPath).text(), loadMoonPolicySources());
    console.log(`CI parity gate policy is valid: ${workflowPath}`);
  } catch (error) {
    console.error(
      `CI parity gate policy failed: ${error instanceof Error ? error.message : String(error)}`
    );
    process.exitCode = 1;
  }
}
