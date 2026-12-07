import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Client } from "@modelcontextprotocol/client";
import { InMemoryTransport, McpServer } from "@modelcontextprotocol/server";
import { afterEach, expect, it, vi } from "vitest";
import { z } from "zod/v4";
import SURFACE from "../../../contracts/mcp-surface-v1.json";
import REPAIR from "../../../contracts/narration-repair-v1.json";
import speechFixture from "../../../contracts/speech-provider-v1.json";
import { BridgeError, type HeadlessClient } from "../src/headless";
import type { HeadlessRequest } from "../src/headless-contract";
import { JobRegistry, type JobTaskContext } from "../src/jobs";
import { NarrationPublicationUnknownError } from "../src/narration-blocks/errors";
import { NarrationRepairWorkflow } from "../src/narration-repair/workflow";
import { resolvedNarrationRequestSchema } from "../src/schemas";
import { registerJobTools } from "../src/server/jobs";
import { registerNarrationRepairTools } from "../src/server/narration-repair";
import type { ServerDependencies } from "../src/server/shared";
import { SpeechApplicationService } from "../src/speech";
import { createNarrationTestProvider } from "./fixtures/narration-blocks-provider";

const MANIFEST = "11111111-1111-4111-8111-111111111110";
const BLOCK = "11111111-1111-4111-8111-111111111112";

const context = (): JobTaskContext => ({
  markNonCancellable: vi.fn(),
  onProgress: vi.fn(),
  signal: new AbortController().signal,
});

const request = (text: string) =>
  resolvedNarrationRequestSchema.parse({
    ...speechFixture.origin.generation.request,
    narrationProfile: {
      id: "11111111-1111-4111-8111-111111111119",
      name: "Pinned",
      version: 1,
    },
    text,
  });

const cleanups: (() => Promise<unknown>)[] = [];
afterEach(async () => {
  await Promise.all(cleanups.splice(0).map((cleanup) => cleanup()));
});

interface Block {
  binding: { assetId: string; durationMs: number };
  displayText: string;
  id: string;
  paragraph: number;
  repair?: { previousAssetId: string; timingPolicy: string };
  request: ReturnType<typeof request>;
  startScalar: number;
}

async function setup() {
  const directory = await mkdtemp(join(tmpdir(), "narration-repair-unit-"));
  cleanups.push(() => rm(directory, { force: true, recursive: true }));
  const f = createNarrationTestProvider(directory);
  const state = {
    blocks: [
      {
        binding: { assetId: "asset-0", durationMs: 400 },
        displayText: "A. ",
        id: "11111111-1111-4111-8111-111111111111",
        paragraph: 0,
        request: request("A."),
        startScalar: 0,
      },
      {
        binding: { assetId: "asset-1", durationMs: 700 },
        displayText: "B.",
        id: BLOCK,
        paragraph: 0,
        request: request("B."),
        startScalar: 3,
      },
    ] as Block[],
    revision: 1,
  };
  const calls: HeadlessRequest[] = [];
  const control: { lost?: boolean; overflow?: number } = {};
  const plan = (input: {
    expectedRevision: number;
    replacement: {
      durationMs: number;
      prepared: { block: { displayText: string } };
    };
    timingPolicy: "keep_timing" | "ripple_owned_sequence";
  }) => {
    const overflow =
      control.overflow ?? Math.max(0, input.replacement.durationMs - 700);
    return {
      acceptable: overflow === 0 || input.timingPolicy !== "keep_timing",
      affectedEndMs: 1200 + overflow,
      affectedStartMs: 500,
      blockId: BLOCK,
      collisions: [],
      createdCaptionCount: 0,
      createdCueCount: 0,
      displayText: input.replacement.prepared.block.displayText,
      durationMs: input.replacement.durationMs,
      expectedRevision: input.expectedRevision,
      itemId: "item-1",
      manifestId: MANIFEST,
      movedBlocks: [],
      movedCaptionIds: [],
      movedCueIds: [],
      overflowMs: overflow,
      previousAssetId: "asset-1",
      previousDisplayText: "B.",
      previousDurationMs: 700,
      removedCaptionIds: [],
      removedCueIds: [],
      sourceSpan: { endScalar: 7, previousEndScalar: 5, startScalar: 3 },
      startMs: 500,
      timingPolicy: input.timingPolicy,
      trackId: "track-audio",
      underflowMs: Math.max(0, 700 - input.replacement.durationMs),
    };
  };
  const headless: Pick<HeadlessClient, "call"> = {
    call: async <T>(req: HeadlessRequest, _schema: z.ZodType<T>) => {
      await Promise.resolve();
      calls.push(structuredClone(req));
      switch (req.operation) {
        case "get_state":
          return {
            project: {
              id: "project",
              narrationManifests: [
                { blocks: state.blocks, id: MANIFEST, maxTextCharacters: 4096 },
              ],
              revision: state.revision,
            },
          } as T;
        // biome-ignore lint/suspicious/noUnnecessaryConditions: HeadlessRequest includes the repair operations; the rule cannot see the union member.
        case "narration_repair_plan":
          if (req.input.expectedRevision !== state.revision) {
            throw new BridgeError("REVISION_CONFLICT", "stale");
          }
          return plan(req.input) as T;
        // biome-ignore lint/suspicious/noUnnecessaryConditions: HeadlessRequest includes the repair operations; the rule cannot see the union member.
        case "narration_repair_preview":
          return {
            artifact: {
              mimeType: "video/mp4",
              relativePath: "previews/repair.mp4",
              sizeBytes: 3,
              warnings: [],
            },
            endMs: 3200,
            plan: plan(req.input),
            startMs: 0,
          } as T;
        // biome-ignore lint/suspicious/noUnnecessaryConditions: HeadlessRequest includes the repair operations; the rule cannot see the union member.
        case "commit_narration_repair": {
          if (req.input.expectedRevision !== state.revision) {
            throw new BridgeError("REVISION_CONFLICT", "stale");
          }
          const block = state.blocks[1] as Block;
          state.blocks[1] = {
            ...block,
            binding: {
              assetId: "asset-2",
              durationMs: req.input.replacement.durationMs,
            },
            displayText: req.input.replacement.prepared.block.displayText,
            repair: {
              previousAssetId: "asset-1",
              timingPolicy: req.input.timingPolicy,
            },
            request: req.input.replacement.prepared.block.request,
          };
          state.revision += 1;
          if (control.lost) {
            throw new BridgeError("INTERNAL_ERROR", "Simulated lost ack");
          }
          return {
            assetId: "asset-2",
            plan: plan(req.input),
            write: {
              aliases: {},
              changedIds: [BLOCK],
              projectId: "project",
              revision: state.revision,
              summary: "Repaired one narration sentence",
              warnings: [],
            },
          } as T;
        }
        default:
          throw new Error(`unexpected operation ${req.operation}`);
      }
    },
  };
  const speech = new SpeechApplicationService(
    f.provider,
    headless as HeadlessClient,
    60_000
  );
  cleanups.push(() => speech.close());
  const workflow = new NarrationRepairWorkflow(headless, speech);
  return { calls, control, f, headless, speech, state, workflow };
}

const prepareInput = (overrides: Record<string, unknown> = {}) => ({
  blockId: BLOCK,
  displayText: "Bee there.",
  expectedRevision: 1,
  manifestId: MANIFEST,
  preview: false as const,
  projectId: "project",
  timingPolicy: "keep_timing" as const,
  ...overrides,
});

it("prepares with the block's pinned request, changing only the wording", async () => {
  const t = await setup();
  const result = await t.workflow.prepare(prepareInput(), context());
  expect(t.f.requests).toHaveLength(1);
  expect(t.f.requests[0]?.text).toBe("Bee there.");
  const planned = t.calls.find((c) => c.operation === "narration_repair_plan");
  if (planned?.operation !== "narration_repair_plan") {
    throw new Error("missing plan call");
  }
  expect(planned.input.replacement.prepared.block.request).toEqual({
    ...request("B."),
    text: "Bee there.",
  });
  expect(planned.input.replacement.prepared.block.startScalar).toBe(3);
  expect(planned.input.replacement.prepared.block.endScalar).toBe(13);
  expect(result.plan.expectedRevision).toBe(1);
  expect(result.repairId).toEqual(expect.any(String));
  expect(t.state.revision).toBe(1);
});

it("rejects a stale prepare and unknown blocks before synthesis", async () => {
  const t = await setup();
  await expect(
    t.workflow.prepare(prepareInput({ expectedRevision: 0 }), context())
  ).rejects.toMatchObject({ code: "REVISION_CONFLICT" });
  await expect(
    t.workflow.prepare(
      prepareInput({ blockId: "00000000-0000-4000-8000-000000000000" }),
      context()
    )
  ).rejects.toMatchObject({ code: "ITEM_NOT_FOUND" });
  expect(t.f.requests).toHaveLength(0);
});

it("replans at a newer revision without new synthesis, then accepts once", async () => {
  const t = await setup();
  const first = await t.workflow.prepare(prepareInput(), context());
  t.state.revision = 2;
  await expect(
    t.workflow.accept(first.repairId, 2, context())
  ).rejects.toMatchObject({ code: "REVISION_CONFLICT" });
  const replanned = await t.workflow.prepare(
    prepareInput({ expectedRevision: 2, repairId: first.repairId }),
    context()
  );
  expect(replanned.repairId).toBe(first.repairId);
  expect(t.f.requests).toHaveLength(1);
  await expect(
    t.workflow.prepare(
      prepareInput({
        displayText: "Other.",
        expectedRevision: 2,
        repairId: first.repairId,
      }),
      context()
    )
  ).rejects.toMatchObject({ code: "VALIDATION_FAILED" });
  const accepted = await t.workflow.accept(first.repairId, 2, context());
  expect(accepted.write.revision).toBe(3);
  expect(accepted.publicationUnknown).toBe(false);
  expect(
    t.calls.filter((c) => c.operation === "commit_narration_repair")
  ).toHaveLength(1);
  await expect(t.workflow.discard(first.repairId)).rejects.toMatchObject({
    code: "GENERATED_ARTIFACT_NOT_FOUND",
  });
});

it("refuses to accept an unacceptable plan and discards without changes", async () => {
  const t = await setup();
  t.control.overflow = 250;
  const prepared = await t.workflow.prepare(prepareInput(), context());
  expect(prepared.plan.acceptable).toBe(false);
  await expect(
    t.workflow.accept(prepared.repairId, 1, context())
  ).rejects.toMatchObject({ code: "VALIDATION_FAILED" });
  await expect(t.workflow.discard(prepared.repairId)).resolves.toEqual({
    discarded: true,
    repairId: prepared.repairId,
  });
  expect(t.state.revision).toBe(1);
  expect(t.f.cleaned).toHaveLength(1);
});

it("quarantines a lost accept acknowledgement until exact reconciliation", async () => {
  const t = await setup();
  const prepared = await t.workflow.prepare(prepareInput(), context());
  t.control.lost = true;
  await expect(
    t.workflow.accept(prepared.repairId, 1, context())
  ).rejects.toBeInstanceOf(NarrationPublicationUnknownError);
  await expect(t.workflow.discard(prepared.repairId)).rejects.toMatchObject({
    code: "VALIDATION_FAILED",
  });
  await expect(
    t.workflow.accept(prepared.repairId, 1, context())
  ).rejects.toMatchObject({ code: "VALIDATION_FAILED" });
  const reconciled = await t.workflow.reconcile(prepared.repairId);
  expect(reconciled).toMatchObject({
    publicationUnknown: false,
    reconciled: true,
  });
  expect(
    t.calls.filter((c) => c.operation === "commit_narration_repair")
  ).toHaveLength(1);
});

it("reports an unmatched reconcile as still uncertain", async () => {
  const t = await setup();
  const prepared = await t.workflow.prepare(prepareInput(), context());
  t.control.lost = true;
  await expect(
    t.workflow.accept(prepared.repairId, 1, context())
  ).rejects.toBeInstanceOf(NarrationPublicationUnknownError);
  (t.state.blocks[1] as Block).displayText = "Someone else.";
  await expect(t.workflow.reconcile(prepared.repairId)).resolves.toEqual({
    publicationUnknown: true,
    reconciled: false,
    repairId: prepared.repairId,
  });
});

it("forwards preview options and returns the review range", async () => {
  const t = await setup();
  const result = await t.workflow.prepare(
    prepareInput({
      preview: { contextAfterMs: 500, contextBeforeMs: 1000, fps: 12 },
      timingPolicy: "ripple_owned_sequence",
    }),
    context()
  );
  const previewed = t.calls.find(
    (c) => c.operation === "narration_repair_preview"
  );
  expect(previewed).toMatchObject({
    contextAfterMs: 500,
    contextBeforeMs: 1000,
    fps: 12,
  });
  expect(result).toMatchObject({ endMs: 3200, startMs: 0 });
});

it("rejects blank or oversized wording before any synthesis", async () => {
  const t = await setup();
  for (const displayText of ["   ", "é".repeat(2049)]) {
    // biome-ignore lint/performance/noAwaitInLoops: Each rejection must leave no provider call behind.
    await expect(
      t.workflow.prepare(prepareInput({ displayText }), context())
    ).rejects.toBeInstanceOf(BridgeError);
  }
  expect(t.f.requests).toHaveLength(0);
  expect(t.calls.some((c) => c.operation.startsWith("narration_repair"))).toBe(
    false
  );
});

it("publishes no session when synthesis fails or is cancelled", async () => {
  const t = await setup();
  t.f.control.failAt = 1;
  await expect(
    t.workflow.prepare(prepareInput(), context())
  ).rejects.toMatchObject({ code: "TTS_PROVIDER_FAILED" });
  const controller = new AbortController();
  t.f.control.before = () => {
    controller.abort();
    return Promise.resolve();
  };
  await expect(
    t.workflow.prepare(prepareInput(), {
      ...context(),
      signal: controller.signal,
    })
  ).rejects.toMatchObject({ code: "JOB_CANCELLED" });
  expect(t.calls.some((c) => c.operation.startsWith("narration_repair"))).toBe(
    false
  );
  expect(t.state.revision).toBe(1);
  // Bounded session capacity is untouched by failed preparations.
  t.f.control.before = undefined;
  t.f.control.failAt = undefined;
  await expect(
    t.workflow.prepare(prepareInput(), context())
  ).resolves.toMatchObject({ plan: { acceptable: true } });
});

it("cannot accept a discarded repair", async () => {
  const t = await setup();
  const prepared = await t.workflow.prepare(prepareInput(), context());
  await t.workflow.discard(prepared.repairId);
  await expect(
    t.workflow.accept(prepared.repairId, 1, context())
  ).rejects.toMatchObject({ code: "GENERATED_ARTIFACT_NOT_FOUND" });
  expect(t.state.revision).toBe(1);
});

const normalize = (value: unknown): unknown => {
  if (Array.isArray(value)) {
    return value.map(normalize);
  }
  if (value && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value)
        .filter(([key]) => key !== "description")
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([key, entry]) => [key, normalize(entry)])
    );
  }
  return value;
};

it("publishes exactly the contract tool catalog, disjoint from the base surface", () => {
  const definitions = new Map<
    string,
    {
      annotations: unknown;
      inputSchema: z.ZodType;
      outputSchema: z.ZodType;
    }
  >();
  registerNarrationRepairTools(
    {
      registerTool: (name: string, definition: never) =>
        definitions.set(name, definition),
    } as never,
    {} as ServerDependencies
  );
  expect([...definitions.keys()].sort()).toEqual(REPAIR.mcpTools);
  const actual = Object.fromEntries(
    [...definitions].map(([name, d]) => [
      name,
      {
        annotations: d.annotations,
        inputSchema: z.toJSONSchema(d.inputSchema, {
          io: "input",
          target: "draft-2020-12",
          unrepresentable: "throw",
        }),
        outputSchema: z.toJSONSchema(d.outputSchema, {
          io: "output",
          target: "draft-2020-12",
          unrepresentable: "throw",
        }),
      },
    ])
  );
  expect(normalize(actual)).toEqual(normalize(REPAIR.toolDefinitions));
  const base = new Set(
    (SURFACE.tools as Array<string | { name: string }>).map((tool) =>
      typeof tool === "string" ? tool : tool.name
    )
  );
  expect(REPAIR.mcpTools.filter((name) => base.has(name))).toEqual([]);
});

it("runs prepare, result and accept end to end over MCP", async () => {
  const t = await setup();
  const jobs = new JobRegistry();
  cleanups.push(() => jobs.close());
  const dependencies = {
    headless: t.headless,
    jobs,
    session: { activeProjectId: null },
    speech: t.speech,
  } as unknown as ServerDependencies;
  const server = new McpServer({ name: "repair-test", version: "1" });
  registerNarrationRepairTools(server, dependencies);
  registerJobTools(server, dependencies);
  const client = new Client({ name: "test", version: "1" });
  const [serverTransport, clientTransport] =
    InMemoryTransport.createLinkedPair();
  await server.connect(serverTransport);
  await client.connect(clientTransport);
  cleanups.push(() => client.close());
  const started = await client.callTool({
    arguments: prepareInput(),
    name: "narration_repair_prepare",
  });
  expect(started.isError).toBeFalsy();
  const { jobId, kind } = started.structuredContent as {
    jobId: string;
    kind: string;
  };
  expect(kind).toBe("tts");
  await vi.waitFor(() => expect(jobs.get(jobId).status).toBe("completed"));
  const result = await client.callTool({
    arguments: { jobId },
    name: "narration_repair_result",
  });
  const outcome = result.structuredContent as {
    plan: { acceptable: boolean };
    repairId: string;
    status: string;
  };
  expect(outcome).toMatchObject({
    plan: { acceptable: true },
    status: "completed",
  });
  const accepted = await client.callTool({
    arguments: { expectedRevision: 1, repairId: outcome.repairId },
    name: "narration_repair_accept",
  });
  expect(accepted.isError).toBeFalsy();
  expect(accepted.structuredContent).toMatchObject({
    assetId: "asset-2",
    publicationUnknown: false,
    write: { revision: 2 },
  });
  const missing = await client.callTool({
    arguments: { jobId: "unknown" },
    name: "narration_repair_result",
  });
  expect(missing.isError).toBe(true);
  const discarded = await client.callTool({
    arguments: { repairId: outcome.repairId },
    name: "narration_repair_discard",
  });
  expect(discarded.isError).toBe(true);
  const unknown = await client.callTool({
    arguments: { expectedRevision: 2, repairId: "unknown" },
    name: "narration_repair_accept",
  });
  expect(unknown.isError).toBe(true);
  const malformed = await client.callTool({
    arguments: { repairId: outcome.repairId },
    name: "narration_repair_accept",
  });
  expect(malformed.isError).toBe(true);
  expect(t.state.revision).toBe(2);
  expect(t.f.requests).toHaveLength(1);
});
