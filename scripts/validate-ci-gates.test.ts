import { describe, expect, it } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { CHANNEL_WORKFLOW_LINE } from "./channel-pack-workflow-projection";
import {
  assertFoundationParityResults,
  discoverActiveOpenSpecChanges,
  type MoonPolicySources,
  validateCiGates,
  validateCiPolicy,
  validateScheduledRulesScreen,
  validateMoonPolicyBoundary,
  validateOpenSpecTask,
} from "./validate-ci-gates";

const workflow = readFileSync(
  resolve(import.meta.dir, "..", ".github", "workflows", "bun-ci.yml"),
  "utf8"
);
const scheduledWorkflow = readFileSync(
  resolve(import.meta.dir, "..", ".github", "workflows", "rules-screen-full.yml"),
  "utf8"
);
const moonConfig = readFileSync(resolve(import.meta.dir, "..", "moon.yml"), "utf8");
const moonWorkspaceConfig = readFileSync(
  resolve(import.meta.dir, "..", ".moon", "workspace.yml"),
  "utf8"
);
const moonToolchainsConfig = readFileSync(
  resolve(import.meta.dir, "..", ".moon", "toolchains.yml"),
  "utf8"
);
const protoConfig = readFileSync(resolve(import.meta.dir, "..", ".prototools"), "utf8");
const bunConfig = readFileSync(resolve(import.meta.dir, "..", "bunfig.toml"), "utf8");
const workflowBootstrapCommand =
  "bun --config=/dev/null --no-env-file run scripts/run-ci-policy.ts --attest-github-output";
const protectedBun = "bun --config=bunfig.toml --no-env-file";

for (const mutation of ["missing", "duplicate", "masked", "moved", "wrong binary"] as const) {
  it(`rejects ${mutation} required channel CLI/native acceptance`, () => {
    const changed = mutation === "missing" ? workflow.replace(CHANNEL_WORKFLOW_LINE, "")
      : mutation === "duplicate" ? workflow.replace(CHANNEL_WORKFLOW_LINE, CHANNEL_WORKFLOW_LINE.repeat(2))
      : mutation === "masked" ? workflow.replace(CHANNEL_WORKFLOW_LINE, CHANNEL_WORKFLOW_LINE.trimEnd() + " || true\n")
      : mutation === "moved" ? workflow.replace(CHANNEL_WORKFLOW_LINE, "") + CHANNEL_WORKFLOW_LINE
      : workflow.replace(CHANNEL_WORKFLOW_LINE, CHANNEL_WORKFLOW_LINE.replace("target/debug/opencut-headless", "target/release/foreign-headless"));
    expect(() => validateCiGates(changed)).toThrow();
  });
}

function moonPolicySources(overrides: Partial<MoonPolicySources> = {}): MoonPolicySources {
  return {
    bun: bunConfig,
    project: moonConfig,
    workspace: moonWorkspaceConfig,
    toolchains: moonToolchainsConfig,
    proto: protoConfig,
    bridgePackage: readFileSync(resolve(import.meta.dir,"..","apps/agent-bridge/package.json"),"utf8"),
    globalTasks: [],
    unexpectedConfigurations: [],
    activeChanges: [],
    ...overrides,
  };
}

function replaceRequired(source: string, needle: string, replacement: string): string {
  expect(source).toContain(needle);
  return source.replace(needle, replacement);
}

function addContinueOnError(source: string, stepName: string): string {
  const declaration = `      - name: ${stepName}\n`;
  return replaceRequired(
    source,
    declaration,
    `${declaration}        continue-on-error: true\n`
  );
}

function addStepProperty(source: string, stepName: string, property: string): string {
  const declaration = `      - name: ${stepName}\n`;
  return replaceRequired(source, declaration, `${declaration}        ${property}\n`);
}

function insertStepBefore(source: string, stepName: string, step: string): string {
  const declaration = `      - name: ${stepName}\n`;
  return replaceRequired(source, declaration, `${step}${declaration}`);
}

function addJobConfiguration(source: string, jobId: string, configuration: string): string {
  const declaration = `  ${jobId}:\n`;
  return replaceRequired(source, declaration, `${declaration}${configuration}`);
}

type EnvironmentScope = "workflow" | "job" | "native" | "validation";

function addEnvironmentVariable(
  source: string,
  scope: EnvironmentScope,
  key: string,
  value: string
): string {
  if (scope === "workflow") {
    return replaceRequired(
      source,
      "name: OpenCut CI\n",
      `name: OpenCut CI\nenv:\n  ${key}: ${value}\n`
    );
  }
  if (scope === "job") {
    return replaceRequired(
      source,
      "  render-parity:\n",
      `  render-parity:\n    env:\n      ${key}: ${value}\n`
    );
  }
  const stepName =
    scope === "native"
      ? "Native audiovisual and lifecycle parity"
      : "Validate Linux render baseline schema";
  const declaration = `      - name: ${stepName}\n        env:\n`;
  return replaceRequired(
    source,
    declaration,
    `${declaration}          ${key}: ${value}\n`
  );
}

function moveUploadBeforeValidation(source: string): string {
  const validationStart = source.indexOf("      - name: Validate Linux render baseline schema\n");
  const uploadStart = source.indexOf("      - name: Upload report-only Linux render baseline\n");
  const foundationStart = source.indexOf("\n  rules-screen-parity:", uploadStart);
  expect(validationStart).toBeGreaterThan(-1);
  expect(uploadStart).toBeGreaterThan(validationStart);
  expect(foundationStart).toBeGreaterThan(uploadStart);
  const validationBlock = source.slice(validationStart, uploadStart);
  const uploadBlock = source.slice(uploadStart, foundationStart);
  return (
    source.slice(0, validationStart) +
    uploadBlock +
    validationBlock +
    source.slice(foundationStart)
  );
}

function moveOpenSpecValidationBeforeToolchain(source: string): string {
  const toolchainStart = source.indexOf("      - name: Setup bootstrap Moon\n");
  const validationStart = source.indexOf("      - name: Validate living specs and active changes\n");
  const contractStart = source.indexOf("\n  contract-parity:", validationStart);
  expect(toolchainStart).toBeGreaterThan(-1);
  expect(validationStart).toBeGreaterThan(toolchainStart);
  expect(contractStart).toBeGreaterThan(validationStart);
  const toolchainBlock = source.slice(toolchainStart, validationStart);
  const validationBlock = source.slice(validationStart, contractStart);
  return (
    source.slice(0, toolchainStart) +
    validationBlock +
    toolchainBlock +
    source.slice(contractStart)
  );
}

describe("foundation parity result assertion", () => {
  it("accepts only six successful prerequisite results with a true policy attestation", () => {
    const results = ["success", "failure", "cancelled", "skipped"];
    const attestations = ["true", "", "false", "unexpected"];
    for (const openspecResult of results) {
      for (const contractResult of results) {
        for (const renderResult of results) {
          for (const rulesScreenResult of results) {
            for (const policyValidated of attestations) {
              if (
                openspecResult === "success" &&
                contractResult === "success" &&
                renderResult === "success" &&
                rulesScreenResult === "success" &&
                policyValidated === "true"
              ) {
                expect(() =>
                  assertFoundationParityResults(
                    openspecResult,
                    contractResult,
                    renderResult,
                    rulesScreenResult,
                    policyValidated,
                    "success",
                    "success"
                  )
                ).not.toThrow();
              } else {
                expect(() =>
                  assertFoundationParityResults(
                    openspecResult,
                    contractResult,
                    renderResult,
                    rulesScreenResult,
                    policyValidated,
                    "success",
                    "success"
                  )
                ).toThrow("foundation parity requires success results and policy attestation");
              }
            }
          }
        }
      }
    }
  });

  it("rejects a failed policy result even when all parity leaves succeed", () => {
    expect(() =>
      assertFoundationParityResults("failure", "success", "success", "success", "true", "success", "success")
    ).toThrow("openspec=failure, contract=success, render=success, rules_screen=success");
  });

  it("rejects a masked policy failure when the job result is success but attestation is absent", () => {
    expect(() =>
      assertFoundationParityResults("success", "success", "success", "success", "", "success", "success")
    ).toThrow("policy_validated=");
  });

  it("rejects failed correctness and packaged smoke even with passing parity", () => {
    expect(() =>
      assertFoundationParityResults("success", "success", "success", "success", "true", "failure", "success")
    ).toThrow("correctness=failure");
    expect(() =>
      assertFoundationParityResults("success", "success", "success", "success", "true", "success", "skipped")
    ).toThrow("packaged_smoke=skipped");
  });
});

describe("OpenSpec task policy attestation", () => {
  it("accepts the checked-in Moon task", () => {
    expect(() => validateOpenSpecTask(moonConfig)).not.toThrow();
  });

  it("validates both structural inputs without owning an output writer", () => {
    expect(() => validateCiPolicy(workflow, moonPolicySources())).not.toThrow();
  });

  it("rejects the retired attestation flag", () => {
    const directory = mkdtempSync(join(tmpdir(), "opencut-policy-attestation-"));
    const outputPath = join(directory, "github-output");
    writeFileSync(outputPath, "existing=value\n", "utf8");
    try {
      const result = Bun.spawnSync({
        cmd: [
          process.execPath,
          "run",
          resolve(import.meta.dir, "validate-ci-gates.ts"),
          "--attest-github-output",
        ],
        cwd: resolve(import.meta.dir, ".."),
        env: { ...process.env, GITHUB_OUTPUT: outputPath },
        stdout: "pipe",
        stderr: "pipe",
      });
      expect(result.exitCode).toBe(1);
      expect(new TextDecoder().decode(result.stderr)).toContain("validation-only");
      expect(readFileSync(outputPath, "utf8")).toBe("existing=value\n");
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("rejects a workflow bootstrap command masked with || true", () => {
    const mutation = replaceRequired(
      workflow,
      `run: ${workflowBootstrapCommand}`,
      `run: ${workflowBootstrapCommand} || true`
    );
    expect(() => validateCiPolicy(mutation, moonPolicySources())).toThrow(
      "openspec validation step must use the exact fail-closed command body"
    );
  });

  it("rejects an altered Moon task", () => {
    const mutation = replaceRequired(
      moonConfig,
      `${protectedBun} run scripts/validate-ci-gates.ts`,
      `${protectedBun} run scripts/validate-ci-gates.ts || true`
    );
    expect(() => validateCiPolicy(workflow, moonPolicySources({ project: mutation }))).toThrow(
      "openspec-validate task must use the exact fail-closed command sequence"
    );
  });

  for (const [description, mutation] of [
    [
      "missing final validator command",
      replaceRequired(
        moonConfig,
        `      ${protectedBun} run scripts/validate-ci-gates.ts\n`,
        ""
      ),
    ],
    [
      "duplicated final validator command",
      replaceRequired(
        moonConfig,
        `      ${protectedBun} run scripts/validate-ci-gates.ts\n`,
        `      ${protectedBun} run scripts/validate-ci-gates.ts\n      ${protectedBun} run scripts/validate-ci-gates.ts\n`
      ),
    ],
    [
      "premature validator command",
      replaceRequired(
        moonConfig,
        `      ${protectedBun} x @fission-ai/openspec@1.5.0 validate --all --strict --no-interactive &&\n      ${protectedBun} run scripts/validate-ci-gates.ts\n`,
        `      ${protectedBun} run scripts/validate-ci-gates.ts &&\n      ${protectedBun} x @fission-ai/openspec@1.5.0 validate --all --strict --no-interactive\n`
      ),
    ],
    [
      "non-fail-closed Moon command boundary",
      replaceRequired(
        moonConfig,
        `      ${protectedBun} run scripts/normalize-openspec-workflows.ts --check &&\n`,
        `      ${protectedBun} run scripts/normalize-openspec-workflows.ts --check\n`
      ),
    ],
    [
      "inline Moon output write",
      replaceRequired(
        moonConfig,
        `      ${protectedBun} run scripts/validate-ci-gates.ts\n`,
        `      echo "validated=true" >> "$GITHUB_OUTPUT"\n      ${protectedBun} run scripts/validate-ci-gates.ts\n`
      ),
    ],
  ] as const) {
    it(`rejects ${description}`, () => {
      expect(() => validateOpenSpecTask(mutation)).toThrow(
        "openspec-validate task must use the exact fail-closed command sequence"
      );
    });
  }

  it("rejects additional Moon task properties", () => {
    expect(() =>
      validateOpenSpecTask(
        replaceRequired(
          moonConfig,
          "  openspec-validate:\n",
          "  openspec-validate:\n    env:\n      BASH_ENV: injected\n"
        )
      )
    ).toThrow("openspec-validate task must contain exactly the approved properties");
  });

  for (const [name, value] of [
    ["empty", "{}"],
    ["BASH_ENV", "scripts/forge-policy.sh"],
    ["PATH", "${PATH}:scripts/fake-bin"],
    ["LD_PRELOAD", "scripts/forge.so"],
    ["LD_AUDIT", "scripts/audit.so"],
    ["NODE_OPTIONS", "--require scripts/forge.cjs"],
    ["CI_LOG_LEVEL", "debug"],
  ] as const) {
    it(`rejects root Moon environment ${name}`, () => {
      const environment =
        name === "empty" ? "env: {}\n" : `env:\n  ${name}: '${value}'\n`;
      expect(() =>
        validateOpenSpecTask(
          replaceRequired(
            moonConfig,
            "$schema: 'https://moonrepo.dev/schemas/project.json'\n",
            `$schema: 'https://moonrepo.dev/schemas/project.json'\n${environment}`
          )
        )
      ).toThrow("root moon config must contain exactly the approved properties");
    });
  }

  for (const override of ["platform: bun", "toolchain: system", "docker: {}"] as const) {
    it(`rejects root Moon execution override ${override}`, () => {
      expect(() =>
        validateOpenSpecTask(
          replaceRequired(
            moonConfig,
            "$schema: 'https://moonrepo.dev/schemas/project.json'\n",
            `$schema: 'https://moonrepo.dev/schemas/project.json'\n${override}\n`
          )
        )
      ).toThrow("root moon config must contain exactly the approved properties");
    });
  }

  it("rejects missing root task-inheritance isolation", () => {
    expect(() =>
      validateOpenSpecTask(
        replaceRequired(
          moonConfig,
          "workspace:\n  inheritedTasks:\n    include: []\n\n",
          ""
        )
      )
    ).toThrow("root moon config must contain exactly the approved properties");
  });

  it("rejects altered root task-inheritance isolation", () => {
    expect(() =>
      validateOpenSpecTask(replaceRequired(moonConfig, "include: []", "include: ['build']"))
    ).toThrow("root moon config inheritedTasks.include");
  });

  it("accepts the complete checked-in Moon execution boundary", () => {
    expect(() => validateMoonPolicyBoundary(moonPolicySources())).not.toThrow();
  });

  it("accepts an archive-only OpenSpec changes directory", () => {
    const directory = mkdtempSync(join(tmpdir(), "opencut-archived-changes-"));
    const changes = join(directory, "changes");
    mkdirSync(join(changes, "archive"), { recursive: true });
    try {
      expect(discoverActiveOpenSpecChanges(changes)).toEqual([]);
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("rejects every unarchived OpenSpec entry independent of entry type or name", () => {
    const directory = mkdtempSync(join(tmpdir(), "opencut-active-changes-"));
    const changes = join(directory, "changes");
    mkdirSync(join(changes, "archive"), { recursive: true });
    mkdirSync(join(changes, "proposal-a"));
    writeFileSync(join(changes, "notes.txt"), "pending", "utf8");
    try {
      expect(discoverActiveOpenSpecChanges(changes)).toEqual(["notes.txt", "proposal-a"]);
      expect(() =>
        validateMoonPolicyBoundary(
          moonPolicySources({ activeChanges: ["proposal-a", "notes.txt"] })
        )
      ).toThrow(
        "unarchived OpenSpec changes block merge readiness: notes.txt, proposal-a"
      );
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  it("rejects a symbolic-link entry as an unarchived OpenSpec change", () => {
    const directory = mkdtempSync(join(tmpdir(), "opencut-linked-change-"));
    const changes = join(directory, "changes");
    const target = join(directory, "target");
    mkdirSync(join(changes, "archive"), { recursive: true });
    mkdirSync(target);
    try {
      symlinkSync(target, join(changes, "linked-change"), "junction");
      expect(discoverActiveOpenSpecChanges(changes)).toEqual(["linked-change"]);
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  for (const boundary of [
    "missing root",
    "file root",
    "missing archive",
    "file archive",
    "linked archive",
  ] as const) {
    it(`rejects an invalid OpenSpec archive boundary: ${boundary}`, () => {
      const directory = mkdtempSync(join(tmpdir(), "opencut-invalid-archive-"));
      const changes = join(directory, "changes");
      try {
        if (boundary === "file root") {
          writeFileSync(changes, "invalid", "utf8");
        } else if (boundary !== "missing root") {
          mkdirSync(changes);
        }
        if (boundary === "file archive") {
          writeFileSync(join(changes, "archive"), "invalid", "utf8");
        }
        if (boundary === "linked archive") {
          const target = join(directory, "archive-target");
          mkdirSync(target);
          symlinkSync(target, join(changes, "archive"), "junction");
        }
        expect(() => discoverActiveOpenSpecChanges(changes)).toThrow(
          boundary === "missing root"
            ? "OpenSpec changes root is missing"
            : boundary === "file root"
              ? "OpenSpec changes root must be an ordinary directory"
            : boundary === "missing archive"
              ? "OpenSpec archive directory is missing"
              : "OpenSpec archive must be an ordinary directory"
        );
      } finally {
        rmSync(directory, { recursive: true, force: true });
      }
    });
  }

  for (const [description, source] of [
    ["missing content", ""],
    ["changed install policy", bunConfig.replace("604800", "0")],
    ["preload", `${bunConfig}\npreload = [\"./scripts/forge-policy.ts\"]\n`],
    ["import", `${bunConfig}\n[run]\npreload = [\"./scripts/forge-policy.ts\"]\n`],
    ["additional setting", `${bunConfig}\nregistry = \"https://example.invalid\"\n`],
  ] as const) {
    it(`rejects canonical Bun configuration ${description}`, () => {
      expect(() =>
        validateMoonPolicyBoundary(moonPolicySources({ bun: source }))
      ).toThrow("bunfig.toml must contain exactly the approved Bun configuration");
    });
  }

  for (const [description, needle, replacement] of [
    [
      "a command without the reviewed Bun config",
      `${protectedBun} run scripts/normalize-openspec-workflows.ts --check`,
      "bun --no-env-file run scripts/normalize-openspec-workflows.ts --check",
    ],
    [
      "a command with automatic dotenv loading",
      `${protectedBun} run scripts/validate-ci-gates.ts`,
      "bun --config=bunfig.toml run scripts/validate-ci-gates.ts",
    ],
    [
      "a policy test command without the real-Moon regression",
      "scripts/run-ci-policy.test.ts scripts/run-ci-policy.integration.test.ts",
      "scripts/run-ci-policy.test.ts",
    ],
  ] as const) {
    it(`rejects ${description}`, () => {
      expect(() => validateOpenSpecTask(replaceRequired(moonConfig, needle, replacement))).toThrow(
        "openspec-validate task must use the exact fail-closed command sequence"
      );
    });
  }

  for (const [description, source, expected] of [
    [
      "redirected default project",
      replaceRequired(moonWorkspaceConfig, "defaultProject: 'root'", "defaultProject: 'web'"),
      'moon workspace defaultProject must equal "root"',
    ],
    [
      "redirected root source",
      replaceRequired(moonWorkspaceConfig, "root: '.'", "root: 'apps/web'"),
      'moon workspace root source must equal "."',
    ],
    [
      "workspace extension",
      replaceRequired(
        moonWorkspaceConfig,
        "$schema: 'https://moonrepo.dev/schemas/workspace.json'\n",
        "$schema: 'https://moonrepo.dev/schemas/workspace.json'\nextends: remote.yml\n"
      ),
      "moon workspace config must contain exactly the approved properties",
    ],
  ] as const) {
    it(`rejects ${description}`, () => {
      expect(() =>
        validateMoonPolicyBoundary(moonPolicySources({ workspace: source }))
      ).toThrow(expected);
    });
  }

  for (const [description, source, expected] of [
    [
      "changed Bun package manager",
      replaceRequired(moonToolchainsConfig, "packageManager: 'bun'", "packageManager: 'npm'"),
      'moon javascript package manager must equal "bun"',
    ],
    [
      "changed Bun version",
      replaceRequired(moonToolchainsConfig, "version: '1.4.0'", "version: '1.4.1'"),
      'moon bun version must equal "1.4.0"',
    ],
    [
      "toolchain extension",
      replaceRequired(
        moonToolchainsConfig,
        "$schema: 'https://moonrepo.dev/schemas/toolchains.json'\n",
        "$schema: 'https://moonrepo.dev/schemas/toolchains.json'\nextends: remote.yml\n"
      ),
      "moon toolchains config must contain exactly the approved properties",
    ],
  ] as const) {
    it(`rejects ${description}`, () => {
      expect(() =>
        validateMoonPolicyBoundary(moonPolicySources({ toolchains: source }))
      ).toThrow(expected);
    });
  }

  it("permits global tasks for non-root projects", () => {
    expect(() =>
      validateMoonPolicyBoundary(
        moonPolicySources({
          globalTasks: [
            {
              path: ".moon/tasks/web.yml",
              source:
                "$schema: 'https://moonrepo.dev/schemas/tasks.json'\ntasks:\n  build:\n    command: 'bun run build'\n",
            },
          ],
        })
      )
    ).not.toThrow();
  });

  for (const [description, source, expected] of [
    ["empty inherited env", "env: {}\ntasks: {}\n", "must not declare inherited env"],
    [
      "inherited BASH_ENV",
      "env:\n  BASH_ENV: scripts/forge-policy.sh\ntasks: {}\n",
      "must not declare inherited env",
    ],
    ["external extension", "extends: remote.yml\ntasks: {}\n", "must not extend another config"],
    ["implicit task options", "taskOptions:\n  allowFailure: true\ntasks: {}\n", "unapproved properties"],
  ] as const) {
    it(`rejects global Moon task ${description}`, () => {
      expect(() =>
        validateMoonPolicyBoundary(
          moonPolicySources({
            globalTasks: [{ path: ".moon/tasks/injected.yml", source }],
          })
        )
      ).toThrow(expected);
    });
  }

  it("rejects unsupported global Moon configuration files", () => {
    expect(() =>
      validateMoonPolicyBoundary(
        moonPolicySources({
          globalTasks: [{ path: ".moon/tasks/injected.json", source: "{}" }],
        })
      )
    ).toThrow("unsupported global Moon task config");
  });

  it("rejects an alternate root Moon configuration", () => {
    expect(() =>
      validateMoonPolicyBoundary(
        moonPolicySources({ unexpectedConfigurations: ["moon.json"] })
      )
    ).toThrow("unexpected Moon configuration may alter policy execution: moon.json");
  });

  it("rejects Moon pipeline extensions", () => {
    expect(() =>
      validateMoonPolicyBoundary(
        moonPolicySources({ unexpectedConfigurations: [".moon/extensions.yml"] })
      )
    ).toThrow("unexpected Moon configuration may alter policy execution");
  });

  for (const [description, source] of [
    ["changed Moon version", protoConfig.replace('moon = "2.3.3"', 'moon = "2.3.4"')],
    ["changed Bun version", protoConfig.replace('bun  = "1.4.0"', 'bun  = "1.4.1"')],
    ["changed Rust version", protoConfig.replace('rust = "1.97.0"', 'rust = "stable"')],
    ["environment injection", `${protoConfig}\n[env]\nBASH_ENV = "scripts/forge.sh"\n`],
    ["plugin injection", `${protoConfig}\n[plugins]\nmoon = "https://example.invalid/moon.wasm"\n`],
  ] as const) {
    it(`rejects .prototools ${description}`, () => {
      expect(() =>
        validateMoonPolicyBoundary(moonPolicySources({ proto: source }))
      ).toThrow(".prototools must contain exactly the approved tool versions");
    });
  }

  it("rejects an alternate proto configuration", () => {
    expect(() =>
      validateMoonPolicyBoundary(
        moonPolicySources({ unexpectedConfigurations: [".prototools.local"] })
      )
    ).toThrow("unexpected Moon configuration may alter policy execution");
  });

  it("rejects the reviewed project-level BASH_ENV bypass", () => {
    const mutation = replaceRequired(
      moonConfig,
      "$schema: 'https://moonrepo.dev/schemas/project.json'\n",
      "$schema: 'https://moonrepo.dev/schemas/project.json'\nenv:\n  BASH_ENV: scripts/forge-policy.sh\n"
    );
    expect(() =>
      validateCiPolicy(workflow, moonPolicySources({ project: mutation }))
    ).toThrow("root moon config must contain exactly the approved properties");
  });
});

describe("CI parity gate policy", () => {
  it("accepts the checked-in workflow", () => {
    expect(() => validateCiGates(workflow)).not.toThrow();
  });

  it("accepts environment configuration on an unrelated optional job", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "\n  packaged-smoke:\n",
          "\n  optional-metadata:\n    name: Optional metadata\n    runs-on: ubuntu-latest\n    env:\n      CI_LOG_LEVEL: info\n    steps:\n      - run: echo optional\n\n  packaged-smoke:\n"
        )
      )
    ).not.toThrow();
  });

  for (const variable of [
    "BASH_ENV",
    "PATH",
    "LD_PRELOAD",
    "LD_AUDIT",
    "NODE_OPTIONS",
    "CI_LOG_LEVEL",
  ]) {
    for (const value of ["value", "${{ github.workspace }}/injected-value"]) {
      it(`rejects workflow ${variable} with value ${value}`, () => {
        expect(() =>
          validateCiGates(addEnvironmentVariable(workflow, "workflow", variable, value))
        ).toThrow("workflow.env must be absent to isolate parity command execution");
      });

      for (const jobId of [
        "openspec",
        "contract-parity",
        "render-parity",
        "rules-screen-parity",
        "foundation-parity",
      ]) {
        it(`rejects ${jobId} ${variable} with value ${value}`, () => {
          expect(() =>
            validateCiGates(
              addJobConfiguration(
                workflow,
                jobId,
                `    env:\n      ${variable}: ${value}\n`
              )
            )
          ).toThrow(`jobs.${jobId}.env must be absent to isolate parity command execution`);
        });
      }
    }
  }

  it("rejects an empty workflow environment map", () => {
    expect(() =>
      validateCiGates(replaceRequired(workflow, "name: OpenCut CI\n", "name: OpenCut CI\nenv: {}\n"))
    ).toThrow("workflow.env must be absent to isolate parity command execution");
  });

  for (const jobId of [
    "openspec",
    "contract-parity",
    "render-parity",
    "rules-screen-parity",
    "foundation-parity",
  ]) {
    it(`rejects an empty ${jobId} environment map`, () => {
      expect(() =>
        validateCiGates(addJobConfiguration(workflow, jobId, "    env: {}\n"))
      ).toThrow(`jobs.${jobId}.env must be absent to isolate parity command execution`);
    });
  }

  for (const [jobId, targetStep, injectedStep] of [
    [
      "contract-parity",
      "Cross-language contract parity",
      "      - name: Rewrite contract fixture\n        run: echo modified > contracts/fixture.json\n",
    ],
    [
      "render-parity",
      "Native audiovisual and lifecycle parity",
      "      - name: Rewrite golden fixture\n        run: echo modified > crates/editor-core/tests/fixtures/render-golden/CURRENT\n",
    ],
  ] as const) {
    it(`rejects an added repository-mutating step in ${jobId}`, () => {
      expect(() =>
        validateCiGates(insertStepBefore(workflow, targetStep, injectedStep))
      ).toThrow(`${jobId} must contain exactly its approved step sequence`);
    });
  }

  it("rejects an additional action in a leaf job", () => {
    expect(() =>
      validateCiGates(
        insertStepBefore(
          workflow,
          "Cross-language contract parity",
          "      - name: Unreviewed preparation action\n        uses: example/setup@v1\n"
        )
      )
    ).toThrow("contract-parity must contain exactly its approved step sequence");
  });

  for (const variable of [
    "OPENCUT_UPDATE_GOLDENS",
    "OPENCUT_CAPTURE_GOLDENS_TO",
  ]) {
    it(`rejects ${variable} persisted through GITHUB_ENV`, () => {
      expect(() =>
        validateCiGates(
          insertStepBefore(
            workflow,
            "Native audiovisual and lifecycle parity",
            `      - name: Persist golden mode\n        run: echo ${variable}=1 >> "$GITHUB_ENV"\n`
          )
        )
      ).toThrow("render-parity must contain exactly its approved step sequence");
    });
  }

  for (const [description, mutation, expected] of [
    [
      "duplicate contract step",
      insertStepBefore(
        workflow,
        "Cross-language contract parity",
        "      - name: Cross-language contract parity\n        working-directory: apps/agent-bridge\n        run: bun run contracts:check\n"
      ),
      "contract-parity must contain exactly its approved step sequence",
    ],
    [
      "missing render validation step",
      replaceRequired(
        workflow,
        "      - name: Validate Linux render baseline schema\n",
        "      - name: Removed render validation step\n"
      ),
      "render-parity.steps[7] must be",
    ],
    [
      "replaced contract install step",
      replaceRequired(
        workflow,
        "      - name: Install JavaScript dependencies\n",
        "      - name: Alternate dependency installation\n"
      ),
      "contract-parity.steps[4] must be",
    ],
    [
      "reordered render steps",
      moveUploadBeforeValidation(workflow),
      "render-parity.steps[7] must be",
    ],
  ] as const) {
    it(`rejects a ${description}`, () => {
      expect(() => validateCiGates(mutation)).toThrow(expected);
    });
  }

  for (const [jobId, stepName] of [
    ["contract-parity", "Cross-language contract parity"],
    ["render-parity", "Native audiovisual and lifecycle parity"],
  ] as const) {
    it(`rejects a custom shell in ${jobId}`, () => {
      expect(() =>
        validateCiGates(addStepProperty(workflow, stepName, "shell: bash"))
      ).toThrow("must contain exactly the approved properties");
    });

    it(`rejects command defaults in ${jobId}`, () => {
      expect(() =>
        validateCiGates(
          addJobConfiguration(
            workflow,
            jobId,
            "    defaults:\n      run:\n        shell: bash\n"
          )
        )
      ).toThrow(`jobs.${jobId}.defaults.run must not alter parity command execution`);
    });

    it(`rejects a container in ${jobId}`, () => {
      expect(() =>
        validateCiGates(
          addJobConfiguration(
            workflow,
            jobId,
            "    container:\n      image: ubuntu:latest\n      env:\n        OPENCUT_UPDATE_GOLDENS: 1\n"
          )
        )
      ).toThrow(`jobs.${jobId}.container must not alter the reviewed runner environment`);
    });
  }

  it("rejects workflow command defaults", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "concurrency:\n",
          "defaults:\n  run:\n    shell: bash\nconcurrency:\n"
        )
      )
    ).toThrow("workflow.defaults.run must not alter parity command execution");
  });

  it("rejects an added OpenSpec preparation step", () => {
    expect(() =>
      validateCiGates(
        insertStepBefore(
          workflow,
          "Validate living specs and active changes",
          "      - name: Prepare policy bypass\n        run: echo OPENCUT_UPDATE_GOLDENS=1 >> \"$GITHUB_ENV\"\n"
        )
      )
    ).toThrow("openspec must contain exactly its approved step sequence");
  });

  it("rejects reordered OpenSpec steps", () => {
    expect(() => validateCiGates(moveOpenSpecValidationBeforeToolchain(workflow))).toThrow(
      "openspec.steps[1] must be"
    );
  });

  for (const [description, needle, replacement, expected] of [
    [
      "changed bootstrap Bun action",
      "uses: oven-sh/setup-bun@v2",
      "uses: oven-sh/setup-bun@v1",
      "openspec bootstrap Bun step must use the unconditional pinned setup action",
    ],
    [
      "changed bootstrap Bun version",
      "bun-version: 1.4.0",
      "bun-version: 1.4.1",
      'openspec bootstrap Bun version must equal "1.4.0"',
    ],
    [
      "enabled Moon auto-install",
      "auto-install: false",
      "auto-install: true",
      "openspec bootstrap Moon must use the exact isolated setup options",
    ],
    [
      "enabled Moon auto-setup",
      "auto-setup: false",
      "auto-setup: true",
      "openspec bootstrap Moon must use the exact isolated setup options",
    ],
    [
      "enabled Moon bootstrap cache",
      "cache: false",
      "cache: true",
      "openspec bootstrap Moon must use the exact isolated setup options",
    ],
    [
      "changed bootstrap Moon version",
      "moon-version: 2.3.3",
      "moon-version: 2.3.4",
      "openspec bootstrap Moon must use the exact isolated setup options",
    ],
  ] as const) {
    it(`rejects ${description}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, needle, replacement))).toThrow(
        expected
      );
    });
  }

  it("rejects extra bootstrap setup options", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "          bun-version: 1.4.0\n",
          "          bun-version: 1.4.0\n          cache: true\n"
        )
      )
    ).toThrow("openspec bootstrap Bun with must contain exactly the approved properties");
  });

  it("rejects an altered OpenSpec validation command", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          `run: ${workflowBootstrapCommand}`,
          `run: ${workflowBootstrapCommand} || true`
        )
      )
    ).toThrow("openspec validation step must use the exact fail-closed command body");
  });

  it("rejects a missing OpenSpec policy step identifier", () => {
    expect(() =>
      validateCiGates(replaceRequired(workflow, "        id: policy\n", ""))
    ).toThrow("openspec validation step must contain exactly the approved properties");
  });

  it("rejects an altered OpenSpec policy step identifier", () => {
    expect(() =>
      validateCiGates(replaceRequired(workflow, "        id: policy\n", "        id: bypass\n"))
    ).toThrow('openspec validation step id must equal "policy"');
  });

  it("rejects a missing OpenSpec policy output", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "    outputs:\n      policy_validated: ${{ steps.policy.outputs.validated }}\n",
          ""
        )
      )
    ).toThrow("jobs.openspec must contain exactly the approved properties");
  });

  it("rejects an extra OpenSpec policy output", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "      policy_validated: ${{ steps.policy.outputs.validated }}\n",
          "      policy_validated: ${{ steps.policy.outputs.validated }}\n      forged: true\n"
        )
      )
    ).toThrow("jobs.openspec.outputs must contain exactly the approved properties");
  });

  for (const output of ["true", "${{ steps.other.outputs.validated }}"]) {
    it(`rejects forged OpenSpec policy output ${output}`, () => {
      expect(() =>
        validateCiGates(
          replaceRequired(
            workflow,
            "policy_validated: ${{ steps.policy.outputs.validated }}",
            `policy_validated: ${output}`
          )
        )
      ).toThrow("jobs.openspec policy_validated must expose the policy step attestation");
    });
  }

  for (const [description, command] of [
    ["a direct Moon target", "moon run root:openspec-validate"],
    [
      "inline output write",
      `${workflowBootstrapCommand}\n          echo \"validated=true\" >> \"$GITHUB_OUTPUT\"`,
    ],
    ["an additional command", `${workflowBootstrapCommand}\n          true`],
    ["a neutralized command", `${workflowBootstrapCommand} || true`],
    [
      "repository Bun config",
      "bun --config=bunfig.toml --no-env-file run scripts/run-ci-policy.ts --attest-github-output",
    ],
    [
      "automatic dotenv loading",
      "bun --config=/dev/null run scripts/run-ci-policy.ts --attest-github-output",
    ],
    [
      "default Bun config",
      "bun --no-env-file run scripts/run-ci-policy.ts --attest-github-output",
    ],
  ] as const) {
    it(`rejects OpenSpec workflow command with ${description}`, () => {
      expect(() =>
        validateCiGates(
          replaceRequired(
            workflow,
            `run: ${workflowBootstrapCommand}`,
            `run: |\n          ${command}`
          )
        )
      ).toThrow("openspec validation step must use the exact fail-closed command body");
    });
  }

  for (const property of ["shell: true {0}", "if: false", "working-directory: ."]) {
    it(`rejects OpenSpec validation property ${property}`, () => {
      expect(() =>
        validateCiGates(
          addStepProperty(workflow, "Validate living specs and active changes", property)
        )
      ).toThrow();
    });
  }

  it("rejects altered OpenSpec checkout history", () => {
    expect(() =>
      validateCiGates(replaceRequired(workflow, "fetch-depth: 0", "fetch-depth: 1"))
    ).toThrow("openspec checkout fetch-depth must equal 0");
  });

  it("rejects a conditional OpenSpec job", () => {
    expect(() =>
      validateCiGates(addJobConfiguration(workflow, "openspec", "    if: false\n"))
    ).toThrow("jobs.openspec must not be conditionally skipped");
  });

  it("rejects OpenSpec command defaults", () => {
    expect(() =>
      validateCiGates(
        addJobConfiguration(
          workflow,
          "openspec",
          "    defaults:\n      run:\n        shell: true {0}\n"
        )
      )
    ).toThrow("jobs.openspec.defaults.run must not alter parity command execution");
  });

  it("rejects an OpenSpec container", () => {
    expect(() =>
      validateCiGates(
        addJobConfiguration(
          workflow,
          "openspec",
          "    container:\n      image: ubuntu:latest\n"
        )
      )
    ).toThrow("jobs.openspec.container must not alter the reviewed runner environment");
  });

  for (const shell of ["bash", "true {0}"]) {
    it(`rejects aggregate custom shell ${shell}`, () => {
      expect(() =>
        validateCiGates(
          addStepProperty(workflow, "Confirm foundation parity gates", `shell: ${shell}`)
        )
      ).toThrow("foundation-parity assertion step must contain exactly the approved properties");
    });
  }

  it("rejects aggregate command defaults", () => {
    expect(() =>
      validateCiGates(
        addJobConfiguration(
          workflow,
          "foundation-parity",
          "    defaults:\n      run:\n        shell: true {0}\n"
        )
      )
    ).toThrow("jobs.foundation-parity.defaults.run must not alter parity command execution");
  });

  it("rejects an aggregate container", () => {
    expect(() =>
      validateCiGates(
        addJobConfiguration(
          workflow,
          "foundation-parity",
          "    container:\n      image: ubuntu:latest\n"
        )
      )
    ).toThrow("jobs.foundation-parity.container must not alter the reviewed runner environment");
  });

  it("rejects an unexpected aggregate assertion property", () => {
    expect(() =>
      validateCiGates(
        addStepProperty(workflow, "Confirm foundation parity gates", "timeout-minutes: 5")
      )
    ).toThrow("foundation-parity assertion step must contain exactly the approved properties");
  });

  it("rejects an additional aggregate result environment key", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "          CONTRACT_PARITY_RESULT: ${{ needs.contract-parity.result }}\n",
          "          CONTRACT_PARITY_RESULT: ${{ needs.contract-parity.result }}\n          EXTRA_RESULT: success\n"
        )
      )
    ).toThrow(
      "foundation-parity assertion env must contain exactly the approved environment keys"
    );
  });

  it("rejects a missing aggregate result environment key", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "          RENDER_PARITY_RESULT: ${{ needs.render-parity.result }}\n",
          ""
        )
      )
    ).toThrow(
      "foundation-parity assertion env must contain exactly the approved environment keys"
    );
  });

  it("rejects a missing aggregate policy attestation binding", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "          OPENSPEC_POLICY_VALIDATED: ${{ needs.openspec.outputs.policy_validated }}\n",
          ""
        )
      )
    ).toThrow(
      "foundation-parity assertion env must contain exactly the approved environment keys"
    );
  });

  it("rejects a forged aggregate policy attestation binding", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "OPENSPEC_POLICY_VALIDATED: ${{ needs.openspec.outputs.policy_validated }}",
          "OPENSPEC_POLICY_VALIDATED: true"
        )
      )
    ).toThrow("foundation-parity must expose the openspec policy attestation");
  });

  it("rejects an unexpected property on an approved leaf step", () => {
    expect(() =>
      validateCiGates(
        addStepProperty(
          workflow,
          "Install deterministic rendering dependencies",
          "timeout-minutes: 5"
        )
      )
    ).toThrow("must contain exactly the approved properties");
  });

  for (const variable of [
    "OPENCUT_UPDATE_GOLDENS",
    "OPENCUT_CAPTURE_GOLDENS_TO",
  ]) {
    for (const scope of [
      "workflow",
      "job",
      "native",
      "validation",
    ] as const) {
      it(`rejects ${variable} at ${scope} scope regardless of value`, () => {
        for (const value of ["1", "0", "disabled"]) {
          expect(() =>
            validateCiGates(addEnvironmentVariable(workflow, scope, variable, value))
          ).toThrow(`must not declare verification-bypassing ${variable}`);
        }
      });
    }
  }

  it("rejects an additional native conformance environment key", () => {
    expect(() =>
      validateCiGates(
        addEnvironmentVariable(workflow, "native", "OPENCUT_UNEXPECTED", "value")
      )
    ).toThrow("render-parity native env must contain exactly the approved environment keys");
  });

  for (const [replacement, expected] of [
    ["", "render-parity native env must contain exactly the approved environment keys"],
    ["          OPENCUT_ANIMATION_CHANNEL_RENDER_REQUIRED: disabled\n", "render-parity native env OPENCUT_ANIMATION_CHANNEL_RENDER_REQUIRED must equal"],
  ] as const) {
    it(`rejects missing or weakened required channel rendering: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(
        workflow,
        "          OPENCUT_ANIMATION_CHANNEL_RENDER_REQUIRED: '1'\n",
        replacement
      ))).toThrow(expected);
    });
  }

  it("rejects an additional report-validation environment key", () => {
    expect(() =>
      validateCiGates(
        addEnvironmentVariable(workflow, "validation", "OPENCUT_UNEXPECTED", "value")
      )
    ).toThrow(
      "render-parity report-validation env must contain exactly the approved environment keys"
    );
  });

  it("rejects a missing leaf job", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "  contract-parity:\n",
          "  renamed-contract-parity:\n"
        )
      )
    ).toThrow("workflow must define jobs.contract-parity");
  });

  it("rejects a missing aggregate dependency", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "needs: [openspec, contract-parity, render-parity, rules-screen-parity, correctness, packaged-smoke]",
          "needs: [contract-parity, render-parity, rules-screen-parity, correctness, packaged-smoke]"
        )
      )
    ).toThrow("must contain exactly openspec, contract-parity, render-parity, rules-screen-parity, correctness, and packaged-smoke");
  });

  it("rejects an altered unconditional aggregate condition", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(workflow, "if: ${{ always() }}", "if: ${{ !cancelled() }}")
      )
    ).toThrow("jobs.foundation-parity.if must equal");
  });

  for (const [variable, jobId] of [
    ["OPENSPEC_RESULT", "openspec"],
    ["CONTRACT_PARITY_RESULT", "contract-parity"],
    ["RENDER_PARITY_RESULT", "render-parity"],
    ["RULES_SCREEN_PARITY_RESULT", "rules-screen-parity"],
  ]) {
    it(`rejects a missing ${jobId} aggregate result`, () => {
      expect(() =>
        validateCiGates(
          replaceRequired(
            workflow,
            `${variable}: \${{ needs.${jobId}.result }}`,
            `${variable}: success`
          )
        )
      ).toThrow(`must expose the ${jobId} result`);
    });
  }

  it("rejects a weakened authoritative contract command", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "run: bun run contracts:check",
          "run: bun run contracts:check || true"
        )
      )
    ).toThrow("contract-parity command step must use the exact fail-closed command body");
  });

  for (const replacement of [
    "",
    "cargo test -p opencut-editor-core --test transform2d || true",
    "cargo test -p opencut-editor-core --test compatibility",
  ]) {
    it(`rejects missing or altered Transform2D native coverage: ${replacement}`, () => {
      expect(() =>
        validateCiGates(
          replaceRequired(
            workflow,
            "cargo test -p opencut-editor-core --test transform2d",
            replacement
          )
        )
      ).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }

  for (const replacement of [
    "",
    "cargo test -p opencut-editor-core --test animation_channels || true",
    "cargo test -p opencut-editor-core --test compatibility",
  ]) {
    it(`rejects missing or altered native channel coverage: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(
        workflow,
        "cargo test -p opencut-editor-core --test animation_channels",
        replacement
      ))).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }

  for (const replacement of [
    "",
    "cargo test -p opencut-editor-core --test font_resolution || true",
    "cargo test -p opencut-editor-core --test compatibility",
  ]) {
    it(`rejects missing or altered native font coverage: ${replacement}`, () => {
      expect(() =>
        validateCiGates(
          replaceRequired(
            workflow,
            "cargo test -p opencut-editor-core --test font_resolution",
            replacement
          )
        )
      ).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }

  for (const command of [
    "cargo test -p opencut-editor-core --test track_mattes_native -- --nocapture",
    "cargo build -p opencut-headless",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/track-matte-native.test.ts",
  ]) {
    for (const [label, replacement] of [
      ["omitted", ""],
      [
        "altered",
        command
          .replace("opencut-editor-core", "opencut-headless")
          .replace("cargo build", "cargo check")
          .replace("track-matte-native.test.ts", "mask-rendering-native.test.ts"),
      ],
      ["success fallback", `${command} || true`],
    ] as const) {
      it(`rejects ${label} mandatory matte command: ${command}`, () => {
        expect(() =>
          validateCiGates(replaceRequired(workflow, command, replacement))
        ).toThrow(
          "render-parity native step must use the exact fail-closed command body"
        );
      });
    }
  }

  it("rejects an instrumented headless build before mandatory MCP matte proof", () => {
    const weakened = replaceRequired(
      workflow,
      "          cargo build -p opencut-headless\n          OPENCUT_HEADLESS_PATH=\"$GITHUB_WORKSPACE/target/debug/opencut-headless\" bun run --cwd apps/agent-bridge tests/channel-packs-workflow.ts\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/track-matte-native.test.ts",
      "          cargo build -p opencut-headless --features raster-cache-test-hooks\n          OPENCUT_HEADLESS_PATH=\"$GITHUB_WORKSPACE/target/debug/opencut-headless\" bun run --cwd apps/agent-bridge tests/channel-packs-workflow.ts\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/track-matte-native.test.ts"
    );
    expect(() => validateCiGates(weakened)).toThrow(
      "render-parity native step must use the exact fail-closed command body"
    );
  });

  for (const command of [
    "cargo test -p opencut-editor-core --test blend_modes_native -- --nocapture",
    "cargo build -p opencut-headless",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/blend-mode-native.test.ts",
  ]) {
    for (const [label, replacement] of [
      ["omitted", ""],
      [
        "altered",
        command
          .replace("opencut-editor-core", "opencut-headless")
          .replace("cargo build", "cargo check")
          .replace("blend-mode-native.test.ts", "mask-rendering-native.test.ts"),
      ],
      ["success fallback", `${command} || true`],
    ] as const) {
      it(`rejects ${label} mandatory blend command: ${command}`, () => {
        expect(() =>
          validateCiGates(replaceRequired(workflow, command, replacement))
        ).toThrow(
          "render-parity native step must use the exact fail-closed command body"
        );
      });
    }
  }

  it("rejects an instrumented headless build before mandatory MCP blend proof", () => {
    const weakened = replaceRequired(
      workflow,
      "          cargo build -p opencut-headless\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/blend-mode-native.test.ts",
      "          cargo build -p opencut-headless --features raster-cache-test-hooks\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/blend-mode-native.test.ts"
    );
    expect(() => validateCiGates(weakened)).toThrow(
      "render-parity native step must use the exact fail-closed command body"
    );
  });

  const orderedEffectCommands = [
    "cargo test -p opencut-editor-core --test ordered_effects_native -- --nocapture",
    "cargo build -p opencut-headless",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/ordered-effect-native.test.ts",
  ] as const;
  const orderedEffectBlock = orderedEffectCommands
    .map((command) => `          ${command}`)
    .join("\n");
  for (const command of orderedEffectCommands) {
    for (const [label, replacement] of [
      ["omitted", ""],
      [
        "altered",
        command
          .replace("opencut-editor-core", "opencut-headless")
          .replace("cargo build", "cargo check")
          .replace("ordered-effect-native.test.ts", "mask-rendering-native.test.ts"),
      ],
      ["success fallback", `${command} || true`],
    ] as const) {
      it(`rejects ${label} mandatory ordered-effect command: ${command}`, () => {
        expect(() =>
          validateCiGates(
            replaceRequired(
              workflow,
              orderedEffectBlock,
              orderedEffectBlock.replace(command, replacement)
            )
          )
        ).toThrow(
          "render-parity native step must use the exact fail-closed command body"
        );
      });
    }
  }

  it("rejects an instrumented headless build before mandatory MCP ordered-effect proof", () => {
    const weakened = replaceRequired(
      workflow,
      "          cargo build -p opencut-headless\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/ordered-effect-native.test.ts",
      "          cargo build -p opencut-headless --features raster-cache-test-hooks\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/ordered-effect-native.test.ts"
    );
    expect(() => validateCiGates(weakened)).toThrow(
      "render-parity native step must use the exact fail-closed command body"
    );
  });

  const parameterizedEffectCommands = [
    "cargo test -p opencut-editor-core --test parameterized_effects_native -- --nocapture",
    "cargo build -p opencut-headless",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/parameterized-effect-native.test.ts",
  ] as const;
  const parameterizedEffectBlock = parameterizedEffectCommands
    .map((command) => `          ${command}`)
    .join("\n");
  for (const command of parameterizedEffectCommands) {
    for (const [label, replacement] of [
      ["omitted", ""],
      [
        "altered",
        command
          .replace("opencut-editor-core", "opencut-headless")
          .replace("cargo build", "cargo check")
          .replace("parameterized-effect-native.test.ts", "mask-rendering-native.test.ts"),
      ],
      ["success fallback", `${command} || true`],
    ] as const) {
      it(`rejects ${label} mandatory parameterized-effect command: ${command}`, () => {
        expect(() =>
          validateCiGates(
            replaceRequired(
              workflow,
              parameterizedEffectBlock,
              parameterizedEffectBlock.replace(command, replacement)
            )
          )
        ).toThrow(
          "render-parity native step must use the exact fail-closed command body"
        );
      });
    }
  }

  it("rejects an instrumented headless build before mandatory MCP parameterized-effect proof", () => {
    const weakened = replaceRequired(
      workflow,
      "          cargo build -p opencut-headless\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/parameterized-effect-native.test.ts",
      "          cargo build -p opencut-headless --features raster-cache-test-hooks\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/parameterized-effect-native.test.ts"
    );
    expect(() => validateCiGates(weakened)).toThrow(
      "render-parity native step must use the exact fail-closed command body"
    );
  });

  const groupCompositingCommands = [
    "cargo test -p opencut-editor-core --test group_compositing_native -- --nocapture",
    "cargo build -p opencut-headless",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/group-compositing-native.test.ts",
  ] as const;
  const groupCompositingBlock = groupCompositingCommands
    .map((command) => `          ${command}`)
    .join("\n");
  for (const command of groupCompositingCommands) {
    for (const [label, replacement] of [
      ["omitted", ""],
      [
        "altered",
        command
          .replace("opencut-editor-core", "opencut-headless")
          .replace("cargo build", "cargo check")
          .replace("group-compositing-native.test.ts", "mask-rendering-native.test.ts"),
      ],
      ["success fallback", `${command} || true`],
    ] as const) {
      it(`rejects ${label} mandatory group-compositing command: ${command}`, () => {
        expect(() =>
          validateCiGates(
            replaceRequired(
              workflow,
              groupCompositingBlock,
              groupCompositingBlock.replace(command, replacement)
            )
          )
        ).toThrow(
          "render-parity native step must use the exact fail-closed command body"
        );
      });
    }
  }

  it("rejects an instrumented headless build before mandatory MCP group-compositing proof", () => {
    const weakened = replaceRequired(
      workflow,
      "          cargo build -p opencut-headless\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/group-compositing-native.test.ts",
      "          cargo build -p opencut-headless --features raster-cache-test-hooks\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/group-compositing-native.test.ts"
    );
    expect(() => validateCiGates(weakened)).toThrow(
      "render-parity native step must use the exact fail-closed command body"
    );
  });

  const heroRevealCommands = [
    "cargo test -p opencut-editor-core --test masked_hero_reveal_native -- --nocapture",
    "cargo build -p opencut-headless",
    "cargo test -p opencut-headless --test masked_hero_reveal_native -- --nocapture",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/masked-hero-reveal-native.test.ts",
  ] as const;
  const heroRevealBlock = heroRevealCommands
    .map((command) => `          ${command}`)
    .join("\n");
  for (const command of heroRevealCommands) {
    for (const [label, replacement] of [
      ["omitted", ""],
      [
        "altered",
        command
          .replace("opencut-editor-core", "opencut-headless")
          .replace("cargo build", "cargo check")
          .replace("cargo test -p opencut-headless", "cargo test -p opencut-desktop")
          .replace("masked-hero-reveal-native.test.ts", "mask-rendering-native.test.ts"),
      ],
      ["success fallback", `${command} || true`],
    ] as const) {
      it(`rejects ${label} mandatory masked-hero-reveal command: ${command}`, () => {
        expect(() =>
          validateCiGates(
            replaceRequired(
              workflow,
              heroRevealBlock,
              heroRevealBlock.replace(command, replacement)
            )
          )
        ).toThrow(
          "render-parity native step must use the exact fail-closed command body"
        );
      });
    }
  }

  it("rejects an instrumented headless build before mandatory MCP masked-hero-reveal proof", () => {
    const weakened = replaceRequired(
      workflow,
      "          cargo build -p opencut-headless\n          cargo test -p opencut-headless --test masked_hero_reveal_native -- --nocapture\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/masked-hero-reveal-native.test.ts",
      "          cargo build -p opencut-headless --features raster-cache-test-hooks\n          cargo test -p opencut-headless --test masked_hero_reveal_native -- --nocapture\n          bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/masked-hero-reveal-native.test.ts"
    );
    expect(() => validateCiGates(weakened)).toThrow(
      "render-parity native step must use the exact fail-closed command body"
    );
  });

  const goldenCommand =
    "cargo test --release -p opencut-editor-core --lib renderer::golden::native_golden_render_conformance -- --exact --nocapture";
  for (const [label, replacement] of [
    ["missing", ""],
    ["debug profile", goldenCommand.replace(" --release", "")],
    ["all-target", goldenCommand.replace(" --lib", "")],
    ["hidden successful output", goldenCommand.replace(" --nocapture", "")],
    ["neutralized failure", `${goldenCommand} || true`],
  ] as const) {
    it(`rejects a ${label} native golden command`, () => {
      expect(() =>
        validateCiGates(replaceRequired(workflow, goldenCommand, replacement))
      ).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }

  it("rejects a golden command moved outside the protected native step", () => {
    const moved = replaceRequired(workflow, goldenCommand, ":");
    expect(() =>
      validateCiGates(
        insertStepBefore(
          moved,
          "Native audiovisual and lifecycle parity",
          `      - name: Unprotected golden command\n        run: ${goldenCommand}\n`
        )
      )
    ).toThrow("render-parity must contain exactly its approved step sequence");
  });

  for (const stepName of [
    "Validate living specs and active changes",
    "Cross-language contract parity",
    "Native audiovisual and lifecycle parity",
    "Validate Linux render baseline schema",
    "Upload report-only Linux render baseline",
    "Confirm foundation parity gates",
  ]) {
    it(`rejects continue-on-error on ${stepName}`, () => {
      expect(() => validateCiGates(addContinueOnError(workflow, stepName))).toThrow(
        "must not ignore failures with continue-on-error"
      );
    });
  }

  for (const jobId of [
    "openspec",
    "contract-parity",
    "render-parity",
    "rules-screen-parity",
    "foundation-parity",
  ]) {
    it(`rejects job-level continue-on-error on ${jobId}`, () => {
      expect(() =>
        validateCiGates(
          replaceRequired(
            workflow,
            `  ${jobId}:\n`,
            `  ${jobId}:\n    continue-on-error: true\n`
          )
        )
      ).toThrow("must not ignore failures with continue-on-error");
    });
  }

  it("rejects the contract command outside its declared workspace", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "working-directory: apps/agent-bridge\n        run: bun run contracts:check",
          "working-directory: .\n        run: bun run contracts:check"
        )
      )
    ).toThrow('working-directory must equal "apps/agent-bridge"');
  });

  it("rejects a mismatched report upload", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "path: target/render-baseline-linux.json",
          "path: target/another-report.json"
        )
      )
    ).toThrow('upload path must equal "target/render-baseline-linux.json"');
  });

  it("rejects report upload before strict validation", () => {
    expect(() => validateCiGates(moveUploadBeforeValidation(workflow))).toThrow(
      "render-parity.steps[7] must be"
    );
  });

  it("propagates a policy-detected environment injection to the aggregate", () => {
    const injectedWorkflow = insertStepBefore(
      workflow,
      "Native audiovisual and lifecycle parity",
      "      - name: Persist golden update mode\n        run: echo OPENCUT_UPDATE_GOLDENS=1 >> \"$GITHUB_ENV\"\n"
    );
    expect(() => validateCiGates(injectedWorkflow)).toThrow(
      "render-parity must contain exactly its approved step sequence"
    );
    expect(() =>
      assertFoundationParityResults("failure", "success", "success", "success", "", "success", "success")
    ).toThrow("foundation parity requires success results");
  });

  it("keeps the aggregate failed when ignored policy failure reports a successful job", () => {
    const ignoredFailureWorkflow = addContinueOnError(
      workflow,
      "Validate living specs and active changes"
    );
    expect(() => validateCiGates(ignoredFailureWorkflow)).toThrow(
      "must not ignore failures with continue-on-error"
    );
    expect(() =>
      assertFoundationParityResults("success", "success", "success", "success", "", "success", "success")
    ).toThrow("policy_validated=");
  });
});

describe("required rules-screen resolution shards", () => {
  const resolutions = "resolution: ['960x540', '1280x720', '1920x1080']";
  const mutateShard = (needle: string, replacement: string): string => {
    const start = workflow.indexOf("  rules-screen-parity:");
    const end = workflow.indexOf("  foundation-parity:", start);
    const section = workflow.slice(start, end);
    return (
      workflow.slice(0, start) +
      replaceRequired(section, needle, replacement) +
      workflow.slice(end)
    );
  };

  it("accepts the complete three-resolution matrix", () => {
    expect(() => validateCiGates(workflow)).not.toThrow();
  });

  for (const replacement of [
    "",
    "timeout-minutes: 120",
    "timeout-minutes: 240",
    "timeout-minutes: '135'",
  ]) {
    it(`rejects an unapproved rules-screen job timeout ${replacement || "(missing)"}`, () => {
      expect(() =>
        validateCiGates(mutateShard("timeout-minutes: 135", replacement)),
      ).toThrow("jobs.rules-screen-parity.timeout-minutes must be 135");
    });
  }

  for (const replacement of [
    "resolution: ['960x540', '1280x720']",
    "resolution: ['960x540', '1280x720', '1280x720']",
    "resolution: ['960x540', '1280x720', '3840x2160']",
    "resolution: ['1280x720', '960x540', '1920x1080']",
  ]) {
    it(`rejects incomplete or altered matrix ${replacement}`, () => {
      expect(() =>
        validateCiGates(replaceRequired(workflow, resolutions, replacement)),
      ).toThrow(
        "jobs.rules-screen-parity.strategy.matrix.resolution must contain exactly the approved ordered values",
      );
    });
  }

  for (const [needle, replacement] of [
    ["fail-fast: false", "fail-fast: true"],
    ["max-parallel: 3", "max-parallel: 1"],
  ] as const) {
    it(`rejects altered matrix execution ${needle}`, () => {
      expect(() => validateCiGates(mutateShard(needle, replacement))).toThrow(
        "jobs.rules-screen-parity.strategy must retain bounded complete matrix execution",
      );
    });
  }

  const listGuard =
    "cargo test --release -p opencut-editor-core --lib -- --list | grep -Fx 'renderer::golden::rules_screen::native_rules_screen_resolution_conformance: test'";
  const exactTest =
    "cargo test --release -p opencut-editor-core --lib renderer::golden::rules_screen::native_rules_screen_resolution_conformance -- --exact --nocapture";
  for (const [needle, replacement] of [
    [listGuard, "echo no tests selected"],
    [
      exactTest,
      "cargo test --release -p opencut-editor-core --lib nonexistent_test -- --exact",
    ],
    [exactTest, `${exactTest} || true`],
  ] as const) {
    it(`rejects zero-test or ignored native command ${replacement}`, () => {
      expect(() =>
        validateCiGates(replaceRequired(workflow, needle, replacement)),
      ).toThrow(
        "rules-screen-parity native step must use the exact fail-closed command body",
      );
    });
  }

  for (const [needle, replacement] of [
    ["OPENCUT_GOLDEN_REQUIRED: '1'", "OPENCUT_GOLDEN_REQUIRED: '0'"],
    ["OPENCUT_RULES_SCREEN_SCOPE: pr", "OPENCUT_RULES_SCREEN_SCOPE: full"],
    [
      "OPENCUT_RULES_SCREEN_RESOLUTION: ${{ matrix.resolution }}",
      "OPENCUT_RULES_SCREEN_RESOLUTION: 960x540",
    ],
    [
      "OPENCUT_TEST_FONT_PATH: /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
      "OPENCUT_TEST_FONT_PATH: missing.ttf",
    ],
  ] as const) {
    it(`rejects altered shard environment ${needle}`, () => {
      expect(() => validateCiGates(mutateShard(needle, replacement))).toThrow(
        "rules-screen-parity native env",
      );
    });
  }

  it("rejects missing native dependencies", () => {
    expect(() =>
      validateCiGates(
        mutateShard(
          "sudo apt-get update && sudo apt-get install -y ffmpeg fonts-dejavu-core",
          "sudo apt-get update && sudo apt-get install -y ffmpeg",
        ),
      ),
    ).toThrow(
      "rules-screen-parity dependency step must use the exact fail-closed command body",
    );
  });

  it("rejects an omitted rules-screen foundation dependency", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(
          workflow,
          "needs: [openspec, contract-parity, render-parity, rules-screen-parity, correctness, packaged-smoke]",
          "needs: [openspec, contract-parity, render-parity, correctness, packaged-smoke]",
        ),
      ),
    ).toThrow(
      "must contain exactly openspec, contract-parity, render-parity, rules-screen-parity, correctness, and packaged-smoke",
    );
  });

  it("rejects ignored shard failures", () => {
    expect(() =>
      validateCiGates(
        addContinueOnError(workflow, "Native rules-screen resolution parity"),
      ),
    ).toThrow("must not ignore failures with continue-on-error");
    expect(() =>
      validateCiGates(
        addJobConfiguration(
          workflow,
          "rules-screen-parity",
          "    continue-on-error: true\n",
        ),
      ),
    ).toThrow("must not ignore failures with continue-on-error");
  });

  it("rejects extra steps and conditional execution", () => {
    expect(() =>
      validateCiGates(
        insertStepBefore(
          workflow,
          "Native rules-screen resolution parity",
          "      - name: Skip a resolution\n        run: echo skipped\n",
        ),
      ),
    ).toThrow(
      "rules-screen-parity must contain exactly its approved step sequence",
    );
    expect(() =>
      validateCiGates(
        addStepProperty(
          workflow,
          "Native rules-screen resolution parity",
          "if: false",
        ),
      ),
    ).toThrow(
      "rules-screen-parity native step must not be conditionally skipped",
    );
  });
});

describe("weekly full rules-screen evidence", () => {
  it("accepts the reviewed weekly and manual full-resolution workflow", () => {
    expect(() => validateScheduledRulesScreen(scheduledWorkflow)).not.toThrow();
    expect(() => validateCiPolicy(workflow, moonPolicySources(), scheduledWorkflow)).not.toThrow();
  });

  it("rejects a missing scheduled workflow before policy attestation", () => {
    expect(() => validateCiPolicy(workflow, moonPolicySources(), "")).toThrow();
  });

  for (const [needle, replacement] of [
    ["17 3 * * 1", "0 3 * * 1"],
    ["  workflow_dispatch:\n", ""],
    ["timeout-minutes: 240", "timeout-minutes: 180"],
    ["contents: read", "contents: write"],
    ["OPENCUT_RULES_SCREEN_SCOPE: full", "OPENCUT_RULES_SCREEN_SCOPE: pr"],
    ["OPENCUT_RULES_SCREEN_RESOLUTION: 1920x1080", "OPENCUT_RULES_SCREEN_RESOLUTION: 1280x720"],
    ["OPENCUT_GOLDEN_REQUIRED: '1'", "OPENCUT_GOLDEN_REQUIRED: '0'"],
    ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "missing.ttf"],
    ["sudo apt-get update && sudo apt-get install -y ffmpeg fonts-dejavu-core", "sudo apt-get update && sudo apt-get install -y ffmpeg"],
    ["cargo test --release -p opencut-editor-core --lib -- --list | grep -Fx 'renderer::golden::rules_screen::native_rules_screen_resolution_conformance: test'", "echo no tests selected"],
    ["cargo test --release -p opencut-editor-core --lib renderer::golden::rules_screen::native_rules_screen_resolution_conformance -- --exact --nocapture", "cargo test --release -p opencut-editor-core --lib nonexistent_test -- --exact"],
  ] as const) {
    it(`rejects weakened scheduled evidence: ${needle}`, () => {
      expect(() => validateScheduledRulesScreen(replaceRequired(scheduledWorkflow, needle, replacement))).toThrow();
    });
  }

  for (const mutation of [
    addContinueOnError(scheduledWorkflow, "Native full rules-screen resolution parity"),
    addStepProperty(scheduledWorkflow, "Native full rules-screen resolution parity", "if: false"),
    addJobConfiguration(scheduledWorkflow, "full-rules-screen-parity", "    continue-on-error: true\n"),
  ]) {
    it("rejects masked or skipped scheduled failures", () => {
      expect(() => validateScheduledRulesScreen(mutation)).toThrow();
    });
  }
});

describe("mandatory native raster-cache CI evidence", () => {
  const start = workflow.indexOf("      - name: Native raster-cache parity\n");
  const end = workflow.indexOf("      - name: Validate Linux render baseline schema\n", start);
  const cacheStep = workflow.slice(start, end);
  const mutateCache = (needle: string, replacement: string) =>
    replaceRequired(workflow, cacheStep, replaceRequired(cacheStep, needle, replacement));
  const commands = [
    "cargo test -p opencut-editor-core --lib raster_cach",
    "cargo test -p opencut-headless --features raster-cache-test-hooks --test render_worker",
    "cargo build -p opencut-headless --features raster-cache-test-hooks",
    "bun run --cwd apps/agent-bridge test:unit --no-file-parallelism tests/render-worker-native.test.ts",
    "cargo build -p opencut-headless",
    "cargo test -p opencut-headless",
  ];

  it("accepts the complete required cache sequence", () => {
    expect(start).toBeGreaterThan(0);
    expect(end).toBeGreaterThan(start);
    expect(() => validateCiGates(workflow)).not.toThrow();
  });

  for (const command of commands) {
    for (const replacement of ["", "echo skipped", `${command} || true`]) {
      it(`rejects altered cache command ${command}: ${replacement}`, () => {
        expect(() => validateCiGates(mutateCache(
          `          ${command}\n`, `          ${replacement}\n`
        ))).toThrow("render-parity cache step must use the exact fail-closed command body");
      });
    }
  }

  for (const [key, value] of [
    ["OPENCUT_FFMPEG_PATH", "ffmpeg"],
    ["OPENCUT_FFPROBE_PATH", "ffprobe"],
    ["OPENCUT_TEST_FONT_PATH", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
    ["OPENCUT_GOLDEN_REQUIRED", "'1'"],
    ["OPENCUT_RASTER_CACHE_TESTS_REQUIRED", "'1'"],
  ]) {
    for (const replacement of ["", `          ${key}: disabled\n`]) {
      it(`rejects missing or weakened cache configuration ${key}: ${replacement}`, () => {
        expect(() => validateCiGates(mutateCache(
          `          ${key}: ${value}\n`, replacement
        ))).toThrow("render-parity cache env");
      });
    }
  }

  for (const command of commands.slice(1, 3)) {
    it(`rejects omitted instrumentation in ${command}`, () => {
      expect(() => validateCiGates(mutateCache(command,
        command.replace(" --features raster-cache-test-hooks", "")
      ))).toThrow("render-parity cache step must use the exact fail-closed command body");
    });
  }

  it("rejects default restoration after compatibility checks", () => {
    expect(() => validateCiGates(mutateCache(
      "          cargo build -p opencut-headless\n          cargo test -p opencut-headless\n",
      "          cargo test -p opencut-headless\n          cargo build -p opencut-headless\n"
    ))).toThrow("render-parity cache step must use the exact fail-closed command body");
  });

  it("rejects a bridge command using the wrong workspace", () => {
    expect(() => validateCiGates(mutateCache("--cwd apps/agent-bridge", "--cwd .")))
      .toThrow("render-parity cache step must use the exact fail-closed command body");
  });

  for (const property of ["if: false", "continue-on-error: true", "shell: bash", "working-directory: apps/agent-bridge"]) {
    it(`rejects cache step override ${property}`, () => {
      expect(() => validateCiGates(addStepProperty(workflow, "Native raster-cache parity", property))).toThrow();
    });
  }

  for (const variable of ["OPENCUT_UPDATE_GOLDENS", "OPENCUT_CAPTURE_GOLDENS_TO", "NODE_OPTIONS"]) {
    it(`rejects extra cache environment ${variable}`, () => {
      expect(() => validateCiGates(mutateCache("        env:\n", `        env:\n          ${variable}: forbidden\n`))).toThrow();
    });
  }

  const install = "      - name: Install render bridge dependencies\n        working-directory: apps/agent-bridge\n        run: bun install --frozen-lockfile\n";
  for (const replacement of ["", install.replace("apps/agent-bridge", "."), install.replace(" --frozen-lockfile", ""), install.replace("bun install --frozen-lockfile", "bun install --frozen-lockfile || true")]) {
    it(`rejects missing or weakened render bridge installation: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, install, replacement))).toThrow();
    });
  }
  for (const property of ["if: false", "continue-on-error: true", "shell: bash", "env: {}"] ) {
    it(`rejects render install override ${property}`, () => {
      expect(() => validateCiGates(addStepProperty(workflow, "Install render bridge dependencies", property))).toThrow();
    });
  }
  it("rejects missing cache step", () => {
    expect(() => validateCiGates(replaceRequired(workflow, cacheStep, "")))
      .toThrow("render-parity must contain exactly its approved step sequence");
  });
});

describe("protected CI duration governance", () => {
  it("accepts the reviewed duration gate", () => {
    expect(() => validateCiGates(workflow)).not.toThrow();
  });

  for (const [job, step] of [
    ["correctness", "Rust tests"],
    ["packaged-smoke", "Isolated packaged smoke"],
  ]) {
    it(`rejects masked ${job} failure`, () => {
      expect(() => validateCiGates(addContinueOnError(workflow, step!))).toThrow("must not ignore failures");
      expect(() => validateCiGates(addJobConfiguration(workflow, job!, "    continue-on-error: true\n"))).toThrow("must not ignore failures");
    });
  }

  for (const job of ["correctness", "packaged-smoke"]) {
    it(`rejects inherited ${job} environment`, () => {
      expect(() => validateCiGates(addJobConfiguration(workflow, job, "    env:\n      CI_LOG_LEVEL: info\n")))
        .toThrow(`jobs.${job}.env must be absent`);
    });
  }

  for (const omitted of ["correctness", "packaged-smoke"]) {
    it(`rejects an omitted ${omitted} prerequisite`, () => {
      const complete =
        "needs: [openspec, contract-parity, render-parity, rules-screen-parity, correctness, packaged-smoke]";
      expect(() =>
        validateCiGates(replaceRequired(workflow, complete, complete.replace(`${omitted}, `, "").replace(`, ${omitted}`, "")))
      ).toThrow("jobs.foundation-parity.needs must contain exactly");
    });
  }

  for (const property of ["if: ${{ false }}", "continue-on-error: true", "shell: bash"]) {
    it(`rejects duration step override ${property}`, () => {
      const mutated = property.startsWith("if:")
        ? replaceRequired(workflow, "      - name: Enforce protected CI duration\n        if: ${{ always() }}", `      - name: Enforce protected CI duration\n        ${property}`)
        : addStepProperty(workflow, "Enforce protected CI duration", property);
      expect(() => validateCiGates(mutated)).toThrow();
    });
  }

  it("rejects a missing duration assertion", () => {
    expect(() => validateCiGates(workflow.replace(/      - name: Enforce protected CI duration[\s\S]*?(?=\n  packaged-smoke:)/, "")))
      .toThrow("foundation-parity must contain exactly its approved step sequence");
  });

  it("rejects a changed API-backed audit command", () => {
    expect(() => validateCiGates(replaceRequired(workflow, "run: bun --config=/dev/null --no-env-file run scripts/ci-duration.ts", "run: echo duration-ok")))
      .toThrow("foundation-parity duration step must use the exact fail-closed command body");
  });

  it("rejects a restored duration exception field", () => {
    expect(() =>
      validateCiGates(
        replaceRequired(workflow, "          GITHUB_RUN_ID: ${{ github.run_id }}", "          GITHUB_RUN_ID: ${{ github.run_id }}\n          CI_DURATION_OWNER: '@matiHirCab'")
      )
    ).toThrow();
  });

  for (const job of ["openspec", "contract-parity", "correctness", "render-parity", "rules-screen-parity", "packaged-smoke"]) {
    it(`rejects missing ${job} timeout`, () => {
      const declaration = `  ${job}:\n`;
      const start = workflow.indexOf(declaration);
      const timeout = "    timeout-minutes: 135\n";
      const timeoutAt = workflow.indexOf(timeout, start);
      expect(timeoutAt).toBeGreaterThan(start);
      expect(() => validateCiGates(workflow.slice(0, timeoutAt) + workflow.slice(timeoutAt + timeout.length))).toThrow();
    });
  }

  for (const job of ["openspec", "contract-parity", "correctness", "render-parity", "packaged-smoke"]) {
    it(`rejects an extended ${job} timeout`, () => {
      const start = workflow.indexOf(`  ${job}:\n`);
      const timeout = "    timeout-minutes: 135\n";
      const timeoutAt = workflow.indexOf(timeout, start);
      expect(timeoutAt).toBeGreaterThan(start);
      expect(() =>
        validateCiGates(workflow.slice(0, timeoutAt) + "    timeout-minutes: 180\n" + workflow.slice(timeoutAt + timeout.length)),
      ).toThrow();
    });
  }
});

describe("required desktop contract native prerequisites",()=>{
  for (const [label,body] of [["omitted",undefined],["replaced","true"],["masked","sudo apt-get update && sudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev || true"]] as const) {
    it(`rejects ${label} native desktop setup`,()=>{
      const expected="      - name: Install desktop native dependencies\n        run: sudo apt-get update && sudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev\n";
      const changed=replaceRequired(workflow,expected,body===undefined?"":`      - name: Install desktop native dependencies\n        run: ${body}\n`);
      expect(()=>validateCiGates(changed)).toThrow();
    });
  }
});

describe("speech alignment mandatory contract consumers", () => {
  for (const consumer of [" --test speech_alignment", " tests/speech-alignment.test.ts"]) {
    it(`rejects omission of ${consumer}`, () => {
      const sources = moonPolicySources();
      const parsed = JSON.parse(sources.bridgePackage!);
      parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, "");
      expect(() => validateMoonPolicyBoundary({...sources, bridgePackage: JSON.stringify(parsed)}))
        .toThrow("exact complete canonical command");
    });
    it(`rejects failure masking for ${consumer}`, () => {
      const sources = moonPolicySources();
      const parsed = JSON.parse(sources.bridgePackage!);
      parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, `${consumer} || true`);
      expect(() => validateMoonPolicyBoundary({...sources, bridgePackage: JSON.stringify(parsed)}))
        .toThrow("exact complete canonical command");
    });
  }
});

describe("known-text alignment mandatory consumer", () => {
  for (const mask of [false, true]) {
    it(`rejects known-text consumer ${mask ? "failure masking" : "omission"}`, () => {
      const sources = moonPolicySources();
      const parsed = JSON.parse(sources.bridgePackage!);
      const consumer = " tests/known-text-alignment.test.ts";
      parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
      expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
    });
  }
});

describe("speech-marker mandatory consumers", () => {
  for (const consumer of [" --test speech_markers", " tests/speech-markers.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects speech-marker consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("audio-bus mandatory consumers", () => {
  for (const consumer of [" --test audio_buses", " tests/audio-buses.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects audio-bus consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("sound-definition mandatory consumers", () => {
  for (const consumer of [" --test sound_events", " tests/semantic-sound-events.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects sound-definition consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});


describe("audio-event mandatory consumers", () => {
  for (const consumer of [" --test audio_events", " tests/audio-events.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects audio-event consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("audio-bus DSP mandatory consumers", () => {
  for (const consumer of [" --test audio_bus_dsp", " tests/audio-bus-dsp.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects audio-bus DSP consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("audio-bus DSP native coverage", () => {
  const command = "cargo test -p opencut-editor-core --lib renderer::golden::audio_bus_dsp::native_audio_bus_dsp_gain_balance_eq_overlap_compression_and_nested_master_conformance -- --exact --nocapture";
  for (const replacement of ["", `${command} || true`]) {
    it(`rejects missing or masked bus DSP native evidence: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, command, replacement))).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }
});


describe("audio-bus ducking mandatory consumers", () => {
  for (const consumer of [" --test audio_bus_ducking", " tests/audio-bus-ducking.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects audio-bus ducking consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("audio-bus ducking native coverage", () => {
  const command = "cargo test -p opencut-editor-core --lib renderer::golden::audio_bus_ducking::native_narration_bus_ducking_attack_release_routing_and_component_conformance -- --exact --nocapture";
  for (const replacement of ["", `${command} || true`]) {
    it(`rejects missing or masked bus ducking native evidence: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, command, replacement))).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }
});


describe("audio analysis mandatory consumers", () => {
  for (const consumer of [" --test audio_analysis", " tests/audio-analysis.test.ts", " tests/audio-analysis-resources.test.ts", " tests/audio-analysis-lifetime.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects analysis consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});
describe("audio analysis native coverage", () => {
  const command = "cargo test -p opencut-editor-core --lib renderer::golden::audio_analysis::native_audio_analysis_original_pcm_statistics_loudness_warm_routes_components_and_resources -- --exact --nocapture";
  for (const replacement of ["", `${command} || true`]) {
    it(`rejects missing or masked analysis native evidence: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, command, replacement))).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }
});

describe("master normalization mandatory consumers", () => {
  for (const consumer of [" --test master_normalization", " tests/master-normalization.test.ts", " tests/master-normalization-lifetime.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects normalization consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("master normalization native coverage", () => {
  const command = "cargo test -p opencut-editor-core --lib renderer::golden::master_normalization::native_two_pass_master_normalization_targets_ranges_drafts_and_failure_conformance -- --exact --nocapture";
  for (const replacement of ["", `${command} || true`]) {
    it(`rejects missing or masked normalization native evidence: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, command, replacement))).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }
});


describe("integrated narration native coverage", () => {
  const command = "cargo test -p opencut-editor-core --lib renderer::golden::narration_fixture::native_narration_cues_presets_events_ducking_and_normalized_preview_export -- --exact --nocapture";
  for (const replacement of ["", `${command} || true`]) {
    it(`rejects missing or masked integrated narration evidence: ${replacement}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, command, replacement))).toThrow("render-parity native step must use the exact fail-closed command body");
    });
  }
});


describe("solid graphic color slot mandatory consumers", () => {
  for (const consumer of [" --test solid_graphic_color_slots", " tests/solid-graphic-color-slots.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects solid graphic consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});


describe("native motif mandatory consumers", () => {
  for (const consumer of [" --test native_motifs", " tests/native-motif-pack.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects native motif consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("native role team mandatory consumers", () => {
  for (const consumer of [" --test native_role_team", " tests/native-role-team.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects native role team consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("narration profile mandatory consumers", () => {
  for (const consumer of [" --test channel_style_packs", " tests/channel-packs.test.ts", " --test narration_profiles", " tests/narration-profiles.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects narration profile consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("narration block mandatory consumers", () => {
  for (const consumer of [" --test narration_blocks", " tests/narration-blocks.test.ts", " tests/narration-blocks-workflow.test.ts", " tests/narration-blocks-cli.test.ts"]) {
    for (const mask of [false, true]) {
      it(`rejects narration block consumer ${consumer} ${mask ? "failure masking" : "omission"}`, () => {
        const sources = moonPolicySources();
        const parsed = JSON.parse(sources.bridgePackage!);
        parsed.scripts["contracts:check"] = parsed.scripts["contracts:check"].replace(consumer, mask ? `${consumer} || true` : "");
        expect(() => validateMoonPolicyBoundary({ ...sources, bridgePackage: JSON.stringify(parsed) })).toThrow("exact complete canonical command");
      });
    }
  }
});

describe("pinned runner, Rust cache and parallel Rust test policy", () => {
  it("accepts the checked-in workflow with pinned Linux runners, cache and nextest", () => {
    expect(() => validateCiGates(workflow)).not.toThrow();
    expect(() => validateScheduledRulesScreen(scheduledWorkflow)).not.toThrow();
  });

  for (const [label, needle, replacement, message] of [
    ["floating Linux runner on a protected job", "    name: Render parity\n    runs-on: ubuntu-24.04", "    name: Render parity\n    runs-on: ubuntu-latest", "jobs.render-parity.runs-on must be ubuntu-24.04"],
    ["floating Linux correctness runner", "os: [ubuntu-24.04, windows-latest, macos-latest]", "os: [ubuntu-latest, windows-latest, macos-latest]", "jobs.correctness.strategy.matrix.os"],
    ["Rust cache that saves from pull requests", "    name: Contract parity\n    runs-on: ubuntu-24.04\n    timeout-minutes: 135\n    steps:\n      - uses: actions/checkout@v4\n      - name: Install desktop native dependencies\n        run: sudo apt-get update && sudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev\n      - name: Setup pinned toolchain\n        uses: moonrepo/setup-toolchain@v0\n        with:\n          auto-install: true\n          auto-setup: true\n      - name: Restore Rust build cache\n        uses: Swatinem/rust-cache@v2\n        with:\n          save-if: ${{ github.ref == 'refs/heads/main' }}", "    name: Contract parity\n    runs-on: ubuntu-24.04\n    timeout-minutes: 135\n    steps:\n      - uses: actions/checkout@v4\n      - name: Install desktop native dependencies\n        run: sudo apt-get update && sudo apt-get install -y libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev\n      - name: Setup pinned toolchain\n        uses: moonrepo/setup-toolchain@v0\n        with:\n          auto-install: true\n          auto-setup: true\n      - name: Restore Rust build cache\n        uses: Swatinem/rust-cache@v2\n        with:\n          save-if: true", "contract-parity Rust cache step must save only from the default branch"],
    ["unpinned nextest installer", "tool: cargo-nextest@0.9.152", "tool: cargo-nextest", "must install exactly cargo-nextest@0.9.152"],
    ["fail-fast nextest run", "cargo nextest run --workspace --no-fail-fast", "cargo nextest run --workspace", "jobs.correctness.steps[9]"],
    ["serial workspace test command", "cargo nextest run --workspace --no-fail-fast", "cargo test --workspace", "jobs.correctness.steps[9]"],
    ["masked nextest failure", "cargo nextest run --workspace --no-fail-fast", "cargo nextest run --workspace --no-fail-fast || true", "jobs.correctness.steps[9]"],
    ["missing doctests", "      - name: Rust doctests\n        run: cargo test --workspace --doc\n", "", "jobs.correctness must contain exactly its approved step sequence"],
  ] as const) {
    it(`rejects a ${label}`, () => {
      expect(() => validateCiGates(replaceRequired(workflow, needle, replacement))).toThrow(message);
    });
  }

  it("rejects a conditional Rust cache that could hide cache configuration", () => {
    expect(() =>
      validateCiGates(addStepProperty(workflow, "Restore Rust build cache", "if: always()"))
    ).toThrow("Rust cache step must use the unconditional pinned Rust cache action");
  });

  it("rejects a floating weekly rules-screen runner", () => {
    expect(() =>
      validateScheduledRulesScreen(replaceRequired(scheduledWorkflow, "runs-on: ubuntu-24.04", "runs-on: ubuntu-latest"))
    ).toThrow("scheduled rules-screen job must use reviewed identity and Linux runner");
  });
});

describe("pinned Rust toolchain resolution", () => {
  it("selects the .prototools Rust version with Clippy and rustfmt for every cargo invocation", () => {
    const toolchain = Bun.TOML.parse(
      readFileSync(resolve(import.meta.dir, "..", "rust-toolchain.toml"), "utf8")
    ) as { toolchain?: Record<string, unknown> };
    const pinned = /^rust\s*=\s*"([^"]+)"$/m.exec(protoConfig)?.[1];
    expect(pinned).toBeDefined();
    expect(Object.keys(toolchain)).toEqual(["toolchain"]);
    expect(toolchain.toolchain).toEqual({
      channel: pinned,
      components: ["clippy", "rustfmt"],
      profile: "minimal",
    });
  });
});
