import { createHash } from "node:crypto";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Client } from "@modelcontextprotocol/client";
import { InMemoryTransport, McpServer } from "@modelcontextprotocol/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { z } from "zod/v4";
import CHANNEL from "../../../contracts/channel-style-packs-v1.json";
import CREATOR from "../../../contracts/creator-mcp-tools-v1.json";
import MCP_SURFACE from "../../../contracts/mcp-surface-v1.json";
import SHORT from "../../../contracts/short-candidate-planning-cli-v1.json";
import speechFixture from "../../../contracts/speech-provider-v1.json";
import { BridgeError, type HeadlessClient } from "../src/headless";
import type { HeadlessRequest } from "../src/headless-contract";
import { JobRegistry } from "../src/jobs";
import {
  type narrationManifestSchema,
  narrationPlanSchema,
  resolvedNarrationRequestSchema,
} from "../src/schemas";
import { registerCreatorTools } from "../src/server/creator";
import { registerJobTools } from "../src/server/jobs";
import type { ServerDependencies } from "../src/server/shared";
import { SpeechApplicationService } from "../src/speech";
import { createNarrationTestProvider } from "./fixtures/narration-blocks-provider";

// Covers openspec/changes/expose-creator-tools-over-mcp requirements:
// catalog, narration workflow, channel packs and short planning over MCP.

const cleanups: (() => Promise<unknown>)[] = [];
afterEach(async () => {
  for (const cleanup of cleanups.splice(0).reverse()) {
    // biome-ignore lint/performance/noAwaitInLoops: Close clients before their services.
    await cleanup();
  }
});

type Responder = (request: HeadlessRequest) => unknown;

const plan = () =>
  narrationPlanSchema.parse({
    blocks: [
      { displayText: "A. ", endScalar: 3, startScalar: 0 },
      { displayText: "B.", endScalar: 5, startScalar: 3 },
    ].map((block, index) => ({
      ...block,
      id: `11111111-1111-4111-8111-11111111111${index + 1}`,
      paragraph: 0,
      request: resolvedNarrationRequestSchema.parse({
        ...speechFixture.origin.generation.request,
        narrationProfile: {
          id: "11111111-1111-4111-8111-111111111119",
          name: "Pinned",
          version: 1,
        },
        text: block.displayText.trim(),
      }),
    })),
    id: "11111111-1111-4111-8111-111111111110",
    maxTextCharacters: 4096,
    sourceText: "A. B.",
  });

// Minimal core stand-in for narration: plan and commit echo a manifest.
const narrationCore = async (request: HeadlessRequest): Promise<unknown> => {
  if (request.operation === "narration_blocks_plan") {
    return plan();
  }
  if (request.operation !== "commit_narration_blocks") {
    throw new Error(`unexpected operation ${request.operation}`);
  }
  const { input } = request;
  let start = input.startMs;
  const blocks: z.infer<typeof narrationManifestSchema>["blocks"] = [];
  for (const [index, generated] of input.blocks.entries()) {
    // biome-ignore lint/performance/noAwaitInLoops: Keep request order.
    const bytes = await readFile(generated.path);
    expect(createHash("sha256").update(bytes).digest("hex")).toHaveLength(64);
    blocks.push({
      ...generated.prepared.block,
      binding: {
        assetId: `asset-${index}`,
        captionRefs: [],
        cueRefs: [],
        durationMs: generated.durationMs,
        itemId: `item-${index}`,
        sourceInMs: 0,
        startMs: start,
        trackId: input.trackId,
      },
      spokenSegments: generated.prepared.spokenSegments,
      spokenText: generated.prepared.spokenText,
    });
    start += generated.durationMs;
  }
  return {
    manifest: {
      blocks,
      id: input.plan.id,
      markerPolicy: input.markerPolicy ?? { type: "none" },
      maxTextCharacters: input.plan.maxTextCharacters,
      sourceText: input.plan.sourceText,
    },
    write: {
      aliases: {},
      changedIds: [],
      projectId: input.projectId,
      revision: 1,
      summary: "fake core",
      warnings: [],
    },
  };
};

const setup = async (respond: Responder = narrationCore) => {
  const directory = await mkdtemp(join(tmpdir(), "creator-tools-"));
  cleanups.push(() => rm(directory, { force: true, recursive: true }));
  const requests: HeadlessRequest[] = [];
  const headless = {
    call: async <T>(request: HeadlessRequest, schema: z.ZodType<T>) => {
      requests.push(request);
      return schema.parse(await respond(request));
    },
  } as unknown as HeadlessClient;
  const { provider } = createNarrationTestProvider(directory);
  const speech = new SpeechApplicationService(provider, headless, 60_000);
  cleanups.push(() => speech.close());
  const jobs = new JobRegistry();
  cleanups.push(() => jobs.close());
  const dependencies = {
    config: {},
    headless,
    jobs,
    session: { activeProjectId: null },
    speech,
  } as unknown as ServerDependencies;
  const server = new McpServer({ name: "creator-test", version: "1" });
  registerCreatorTools(server, dependencies);
  registerJobTools(server, dependencies);
  const client = new Client({ name: "test", version: "1" });
  const [serverTransport, clientTransport] =
    InMemoryTransport.createLinkedPair();
  await server.connect(serverTransport);
  await client.connect(clientTransport);
  cleanups.push(() => client.close());
  cleanups.push(() => server.close());
  const call = async (name: string, args: Record<string, unknown> = {}) => {
    const result = await client.callTool({ arguments: args, name });
    return {
      isError: result.isError === true,
      value: result.structuredContent as Record<string, unknown>,
    };
  };
  return { call, client, requests };
};

const normalize = (value: unknown): unknown => {
  if (Array.isArray(value)) {
    return value.map(normalize);
  }
  if (value !== null && typeof value === "object") {
    return Object.fromEntries(
      Object.entries(value as Record<string, unknown>)
        .filter(([key]) => key !== "description")
        .sort(([left], [right]) => left.localeCompare(right))
        .map(([key, child]) => [key, normalize(child)])
    );
  }
  return value;
};

describe("creator tool catalog", () => {
  it("registers exactly the canonical creator definitions, disjoint from the base surface", () => {
    const definitions = new Map<
      string,
      {
        annotations: Record<string, unknown>;
        inputSchema: z.ZodType;
        outputSchema: z.ZodType;
      }
    >();
    const harness = {
      registerTool: (
        name: string,
        definition: typeof definitions extends Map<string, infer D> ? D : never
      ) => definitions.set(name, definition),
    };
    registerCreatorTools(
      harness as unknown as McpServer,
      {} as ServerDependencies
    );
    const json = (schema: z.ZodType, io: "input" | "output") =>
      normalize(
        z.toJSONSchema(schema, {
          io,
          target: "draft-2020-12",
          unrepresentable: "throw",
        })
      );
    const registered = Object.fromEntries(
      [...definitions.entries()]
        .sort(([left], [right]) => left.localeCompare(right))
        .map(([name, definition]) => [
          name,
          {
            annotations: normalize(definition.annotations),
            inputSchema: json(definition.inputSchema, "input"),
            outputSchema: json(definition.outputSchema, "output"),
          },
        ])
    );
    expect(Object.keys(registered)).toEqual(CREATOR.tools);
    expect(registered).toEqual(CREATOR.toolDefinitions);
    expect(
      CREATOR.tools.filter((name) => MCP_SURFACE.tools.includes(name))
    ).toEqual([]);
  });

  it("keeps the creator tools compact in tools/list", async () => {
    const { client } = await setup();
    const { tools } = await client.listTools();
    const creator = tools.filter((tool) => CREATOR.tools.includes(tool.name));
    expect(creator.map((tool) => tool.name).sort()).toEqual(CREATOR.tools);
    // Channel pack packages are opaque in output schemas; the native
    // component schema must never be inlined into this surface.
    expect(JSON.stringify(creator).length).toBeLessThan(64 * 1024);
  });
});

describe("narration blocks over MCP", () => {
  it("plans, previews as a job, reads the group and commits one manifest", async () => {
    const { call, requests } = await setup();
    const planned = await call("narration_blocks_plan", {
      expectedVersion: 1,
      maxTextCharacters: 4096,
      profileId: "11111111-1111-4111-8111-111111111119",
      sourceText: "A. B.",
    });
    expect(planned.isError).toBe(false);
    expect(planned.value).toEqual(plan());

    const queued = await call("narration_blocks_preview", {
      plan: planned.value,
    });
    expect(queued.isError).toBe(false);
    expect(queued.value.kind).toBe("tts");
    const jobId = queued.value.jobId as string;
    await vi.waitFor(async () => {
      const status = await call("job_get_status", { jobId });
      expect(status.value.status).toBe("completed");
    });
    const preview = await call("narration_blocks_preview_result", { jobId });
    expect(preview.value).toMatchObject({
      jobId,
      ready: true,
      status: "completed",
    });
    const completed = preview.value.completed as { blockId: string }[];
    expect(completed.map((block) => block.blockId)).toEqual(
      plan().blocks.map((block) => block.id)
    );

    const committed = await call("narration_blocks_commit", {
      expectedRevision: 0,
      groupId: preview.value.groupId,
      projectId: "project",
      startMs: 100,
      trackId: "audio",
    });
    expect(committed.isError).toBe(false);
    expect(committed.value).toMatchObject({
      manifest: { id: plan().id },
      publicationUnknown: false,
      write: { projectId: "project", revision: 1 },
    });
    expect(
      requests.filter((r) => r.operation === "commit_narration_blocks")
    ).toHaveLength(1);

    // A committed group is released and cannot be published twice.
    const again = await call("narration_blocks_commit", {
      expectedRevision: 1,
      groupId: preview.value.groupId,
      projectId: "project",
      startMs: 100,
      trackId: "audio",
    });
    expect(again.isError).toBe(true);
    expect(again.value.error).toMatchObject({ code: "VALIDATION_FAILED" });
  });

  it("records a failed preview job when no group can be created", async () => {
    const { call } = await setup();
    const queued = await call("narration_blocks_preview", {
      plan: { ...plan(), blocks: [] },
    });
    const jobId = queued.value.jobId as string;
    await vi.waitFor(async () => {
      const status = await call("job_get_status", { jobId });
      expect(status.value.status).toBe("failed");
    });
    const preview = await call("narration_blocks_preview_result", { jobId });
    expect(preview.value).toMatchObject({
      completed: [],
      error: { code: "VALIDATION_FAILED" },
      ready: false,
      status: "failed",
    });
  });

  it("discards a ready group and rejects unknown groups and jobs", async () => {
    const { call } = await setup();
    const queued = await call("narration_blocks_preview", { plan: plan() });
    const jobId = queued.value.jobId as string;
    await vi.waitFor(async () => {
      const status = await call("job_get_status", { jobId });
      expect(status.value.status).toBe("completed");
    });
    const { groupId } = (
      await call("narration_blocks_preview_result", { jobId })
    ).value;
    const discarded = await call("narration_blocks_discard", { groupId });
    expect(discarded.value).toMatchObject({
      discarded: true,
      groupId,
      publicationUnknown: false,
    });
    for (const [name, args] of [
      ["narration_blocks_discard", { groupId }],
      ["narration_blocks_reconcile", { groupId }],
    ] as const) {
      // biome-ignore lint/performance/noAwaitInLoops: Calls share one session.
      const result = await call(name, args);
      expect(result.isError).toBe(true);
      expect(result.value.error).toMatchObject({ code: "VALIDATION_FAILED" });
    }
    const missing = await call("narration_blocks_preview_result", {
      jobId: "missing",
    });
    expect(missing.value.error).toMatchObject({ code: "JOB_NOT_FOUND" });
  });
});

const saved = {
  id: "00000000-0000-4000-8000-000000000211",
  package: CHANNEL.package,
  version: 1,
};
const write = {
  aliases: {},
  changedIds: [],
  projectId: "target_project",
  revision: 1,
  summary: "fake core",
  warnings: [],
};
const channelCore: Responder = (request) => {
  switch (request.operation) {
    case "channel_pack_list":
      return { packs: [] };
    case "channel_pack_capture":
    case "channel_pack_update":
      return { pack: saved, warnings: [] };
    case "channel_pack_apply":
      return {
        captionRole: null,
        components: [],
        narrationProfile: null,
        pack: { id: saved.id, name: "Pack", version: 1 },
        write,
      };
    default:
      return saved;
  }
};

describe("channel style packs over MCP", () => {
  it("forwards every canonical request unchanged to the core", async () => {
    const { call, requests } = await setup(channelCore);
    for (const request of CHANNEL.requests) {
      const { operation, ...fields } = request as Record<string, unknown>;
      const args =
        operation === "channel_pack_capture"
          ? (fields.capture as Record<string, unknown>)
          : fields;
      // biome-ignore lint/performance/noAwaitInLoops: Keep request order.
      const result = await call(operation as string, args);
      expect(result.isError, operation as string).toBe(false);
    }
    expect(requests).toEqual(CHANNEL.requests);
  });

  it("returns portable package JSON that imports back unchanged", async () => {
    const { call, requests } = await setup(channelCore);
    const exported = await call("channel_pack_get", {
      asPackageJson: true,
      packId: saved.id,
    });
    expect(JSON.parse(exported.value.packageJson as string)).toEqual(
      CHANNEL.package
    );
    await call("channel_pack_import", {
      name: "Copy",
      packageJson: exported.value.packageJson,
    });
    expect(requests.at(-1)).toEqual({
      name: "Copy",
      operation: "channel_pack_import",
      packageJson: exported.value.packageJson,
    });
  });

  it("rejects oversized packages and closed-field violations before the core", async () => {
    const { call, requests } = await setup(channelCore);
    const large = await call("channel_pack_import", {
      name: "Large",
      packageJson: "x".repeat(8 * 1024 * 1024 + 1),
    });
    expect(large.value.error).toMatchObject({ code: "INVALID_ARGUMENT" });
    const capture = CHANNEL.requests.find(
      (request) => request.operation === "channel_pack_capture"
    )?.capture;
    const extra = await call("channel_pack_capture", {
      ...capture,
      script: "x",
    });
    expect(extra.isError).toBe(true);
    expect(requests).toEqual([]);
  });

  it("passes core failures through with their stable code", async () => {
    const { call } = await setup(() => {
      throw new BridgeError("REVISION_CONFLICT", "stale pack version");
    });
    const result = await call("channel_pack_list");
    expect(result.value.error).toMatchObject({
      code: "REVISION_CONFLICT",
      retryable: true,
    });
  });
});

const { source } = SHORT;
const resolved = (revision = source.revision) => ({
  assetId: source.assetId,
  contentHash: { ...source.contentHash },
  path: "/private/managed-source.wav",
  probe: {
    audioChannels: 1,
    audioCodec: "pcm_s16le",
    audioSampleRateHz: 48_000,
    durationMs: 2000,
    formatName: "wav",
    hasAudio: true,
    hasVideo: false,
    videoCodec: null,
    videoHeight: null,
    videoWidth: null,
  },
  projectId: source.projectId,
  revision,
});

describe("short candidate planning over MCP", () => {
  it("returns the same plan as the source planner without managed paths", async () => {
    const { call, requests } = await setup(() => resolved());
    const result = await call(
      "short_candidates_plan",
      SHORT.valid[0]?.input as Record<string, unknown>
    );
    expect(result.isError).toBe(false);
    expect(result.value).toMatchObject({ ok: true });
    expect(JSON.stringify(result.value)).not.toContain("/private");
    expect(requests.map((r) => r.operation)).toEqual([
      "resolve_asset_input",
      "resolve_asset_input",
    ]);
  });

  it("maps a changed source revision to REVISION_CONFLICT", async () => {
    const { call } = await setup(() => resolved(source.revision + 1));
    const result = await call(
      "short_candidates_plan",
      SHORT.valid[0]?.input as Record<string, unknown>
    );
    expect(result.isError).toBe(true);
    expect(result.value.error).toMatchObject({
      code: "REVISION_CONFLICT",
      retryable: false,
    });
  });
});
