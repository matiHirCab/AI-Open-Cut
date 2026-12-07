import { z } from "zod/v4";

import {
  channelApplyInputSchema,
  channelApplyResultSchema,
  channelCaptureSchema,
  channelListSchema,
  channelPackSchema,
  channelRequestSchema,
} from "../channel-packs/contract";
import { BridgeError, type HeadlessClient } from "../headless";
import type { JobTaskContext } from "../jobs";
import { narrationCaptionOptionsSchema } from "../narration-blocks/transport";
import {
  NarrationBlocksWorkflow,
  narrationFailure,
} from "../narration-blocks/workflow";
import {
  jobSchema,
  narrationManifestSchema,
  narrationPlanInputSchema,
  narrationPlanSchema,
  speechMarkerPolicySchema,
  writeResultSchema,
} from "../schemas";
import {
  PLANNING_LIMITS,
  PlanningError,
  shortPlanningInputSchema,
  shortPlanningSuccessSchema,
} from "../short-candidates/contract";
import { ShortCandidatePlanner } from "../short-candidates/service";
import type { SpeechApplicationService } from "../speech";
import {
  DESTRUCTIVE,
  failure,
  READ_ONLY,
  type Server,
  type ServerDependencies,
  success,
  WRITE,
} from "./shared";

// Creator workflows that previously ran only as source JSON-lines CLIs. Each
// tool is a thin adapter over the same application service the CLI uses, so
// domain validation stays in editor-core. Schemas stay deliberately compact:
// large native payloads (channel pack packages) are declared as opaque objects
// in output schemas and still validated by the existing transport parsers.

const integer = z.int().nonnegative();
const id = z.string().min(1);
const warnings = z.array(z.string());
const failureBody = z
  .object({ code: z.string(), message: z.string(), retryable: z.boolean() })
  .strict();
const completedBlock = z
  .object({
    blockId: id,
    durationMs: integer,
    expiresAtMs: integer,
    token: id,
  })
  .strict();

const narrationPreviewResultSchema = z
  .object({
    completed: z.array(completedBlock),
    error: failureBody.optional(),
    groupId: id.optional(),
    jobId: id,
    ready: z.boolean(),
    status: z.enum(["running", "completed", "failed"]),
  })
  .strict();
const narrationCommitResultSchema = z
  .object({
    manifest: narrationManifestSchema,
    publicationUnknown: z.literal(false),
    write: writeResultSchema,
  })
  .strict();
const narrationReconcileResultSchema = z
  .object({
    groupId: id,
    manifestId: id,
    publicationUnknown: z.boolean(),
    reconciled: z.boolean(),
    revision: integer.optional(),
    warnings: z.array(z.unknown()).optional(),
  })
  .strict();
const narrationDiscardResultSchema = z
  .object({
    discarded: z.literal(true),
    groupId: id,
    publicationUnknown: z.boolean(),
    warnings: z.array(z.unknown()),
  })
  .strict();

// Packages hold native component recipes and base64 fonts (up to 8 MiB). The
// declared output stays opaque; channelPackSchema validates the real response.
const opaque = z.record(z.string(), z.unknown());
const channelPackOutputSchema = z
  .object({ id, package: opaque, version: integer })
  .strict();
const channelCaptureOutputSchema = z
  .object({ pack: channelPackOutputSchema, warnings })
  .strict();
const channelPackExportSchema = z
  .object({ id, packageJson: z.string(), version: integer })
  .strict();

const PREVIEW_RESULTS_RETAINED = 16;

interface PreviewOutcome {
  completed: z.infer<typeof completedBlock>[];
  error?: z.infer<typeof failureBody>;
  groupId?: string;
  ready: boolean;
  status: "running" | "completed" | "failed";
}

interface CreatorState {
  previews: Map<string, PreviewOutcome>;
  workflow: NarrationBlocksWorkflow;
}

// HTTP transport may build one McpServer per request. Narration groups and
// preview outcomes must outlive a single request, so state is keyed by the
// process-wide speech service instead of the server instance.
const STATES = new WeakMap<SpeechApplicationService, CreatorState>();
const stateFor = (
  headless: HeadlessClient,
  speech: SpeechApplicationService
): CreatorState => {
  let state = STATES.get(speech);
  if (!state) {
    state = {
      previews: new Map(),
      workflow: new NarrationBlocksWorkflow(headless, speech),
    };
    STATES.set(speech, state);
  }
  return state;
};

const retain = (
  previews: Map<string, PreviewOutcome>,
  jobId: string,
  outcome: PreviewOutcome
) => {
  previews.delete(jobId);
  previews.set(jobId, outcome);
  while (previews.size > PREVIEW_RESULTS_RETAINED) {
    const oldest = previews.keys().next().value;
    if (oldest === undefined) {
      break;
    }
    previews.delete(oldest);
  }
};

// Commit runs inside the tool call. Publication is a single core transaction
// that the workflow marks non-cancellable, so no abort source is offered.
const inlineContext = (): JobTaskContext => ({
  markNonCancellable: () => {
    /* The call is awaited to settlement. */
  },
  onProgress: () => {
    /* Results are returned as the tool response. */
  },
  signal: new AbortController().signal,
});

const planningError = (error: unknown) => {
  if (error instanceof PlanningError) {
    const code = {
      input: "INVALID_ARGUMENT",
      internal: "INTERNAL_ERROR",
      limit: "INVALID_ARGUMENT",
      source: "VALIDATION_FAILED",
      stale: "REVISION_CONFLICT",
    }[error.kind];
    return new BridgeError(code, error.message, false, { cause: error });
  }
  return error;
};

const channelCall = async <T extends z.ZodType>(
  headless: HeadlessClient,
  fields: Record<string, unknown>,
  schema: T
): Promise<z.output<T>> => {
  const parsed = channelRequestSchema.safeParse(fields);
  if (!parsed.success) {
    throw new BridgeError(
      "INVALID_ARGUMENT",
      "Invalid closed channel pack fields"
    );
  }
  return (await headless.call(parsed.data, schema)) as z.output<T>;
};

export const registerCreatorTools = (
  server: Server,
  { headless, jobs, speech }: ServerDependencies
) => {
  const state = () => stateFor(headless, speech);
  const run = async (action: () => Promise<unknown>) => {
    try {
      return success((await action()) as Record<string, unknown>);
    } catch (error) {
      return failure(error);
    }
  };

  server.registerTool(
    "narration_blocks_plan",
    {
      annotations: READ_ONLY,
      description:
        "Split narration text into stable blocks with a pinned profile. No synthesis or project change. Pass the returned plan to narration_blocks_preview.",
      inputSchema: narrationPlanInputSchema,
      outputSchema: narrationPlanSchema,
    },
    (input) => run(() => state().workflow.plan(input))
  );
  server.registerTool(
    "narration_blocks_preview",
    {
      annotations: WRITE,
      description:
        "Queue speech for every block of a plan (max 32). Poll job_get, then read narration_blocks_preview_result. Pass groupId to resume a partial group.",
      inputSchema: z
        .object({ groupId: id.optional(), plan: narrationPlanSchema })
        .strict(),
      outputSchema: jobSchema,
    },
    ({ groupId, plan }) => {
      try {
        const { previews, workflow } = state();
        const job = jobs.startTask(
          "tts",
          "narration-preview",
          0,
          async (context: JobTaskContext) => {
            const jobId = context.jobId ?? "";
            const result = await workflow.preview(plan, context, groupId);
            const outcome: PreviewOutcome = {
              completed: result.completed,
              groupId: result.groupId,
              ready: result.ready,
              status: result.ready ? "completed" : "failed",
              ...("error" in result && result.error
                ? { error: result.error }
                : {}),
            };
            retain(previews, jobId, outcome);
            if (outcome.error) {
              throw new BridgeError(
                outcome.error.code,
                outcome.error.message,
                outcome.error.retryable
              );
            }
            return {};
          },
          (settlement) => {
            // Group errors are retained above. Failures before a group exists
            // (busy session, invalid plan, cancelled before entry) land here.
            if (previews.get(settlement.job.jobId)?.status === "running") {
              retain(previews, settlement.job.jobId, {
                completed: [],
                error: narrationFailure(settlement.error),
                ready: false,
                status: "failed",
              });
            }
            return Promise.resolve();
          }
        );
        retain(previews, job.jobId, {
          completed: [],
          ready: false,
          status: "running",
        });
        return success(job);
      } catch (error) {
        return failure(error);
      }
    }
  );
  server.registerTool(
    "narration_blocks_preview_result",
    {
      annotations: READ_ONLY,
      description:
        "Read a narration preview job's group: groupId, per-block preview tokens and readiness.",
      inputSchema: z.object({ jobId: id }).strict(),
      outputSchema: narrationPreviewResultSchema,
    },
    ({ jobId }) =>
      run(() => {
        const outcome = state().previews.get(jobId);
        if (!outcome) {
          throw new BridgeError(
            "JOB_NOT_FOUND",
            "No narration preview is retained for this job"
          );
        }
        return Promise.resolve({ jobId, ...outcome });
      })
  );
  server.registerTool(
    "narration_blocks_commit",
    {
      annotations: WRITE,
      description:
        "Insert a ready preview group on an audio track as one undoable edit, with optional captions and markers.",
      inputSchema: z
        .object({
          caption: narrationCaptionOptionsSchema.optional(),
          expectedRevision: integer,
          groupId: id,
          markerPolicy: speechMarkerPolicySchema.optional(),
          projectId: id,
          startMs: integer,
          trackId: id,
        })
        .strict(),
      outputSchema: narrationCommitResultSchema,
    },
    (input) =>
      run(() => {
        const { caption, markerPolicy, ...rest } = input;
        return state().workflow.commit(
          {
            ...rest,
            ...(caption === undefined ? {} : { caption }),
            ...(markerPolicy === undefined ? {} : { markerPolicy }),
          },
          inlineContext()
        );
      })
  );
  server.registerTool(
    "narration_blocks_reconcile",
    {
      annotations: { ...WRITE, idempotentHint: true },
      description:
        "After a commit with unknown outcome, check the project for the expected narration and release the group if it landed.",
      inputSchema: z.object({ groupId: id }).strict(),
      outputSchema: narrationReconcileResultSchema,
    },
    ({ groupId }) => run(() => state().workflow.reconcile(groupId))
  );
  server.registerTool(
    "narration_blocks_discard",
    {
      annotations: DESTRUCTIVE,
      description:
        "Drop a retained preview group. Set abandon to release a group whose commit outcome is unknown.",
      inputSchema: z
        .object({ abandon: z.boolean().optional(), groupId: id })
        .strict(),
      outputSchema: narrationDiscardResultSchema,
    },
    ({ abandon, groupId }) =>
      run(() => state().workflow.discard(groupId, abandon === true))
  );

  server.registerTool(
    "channel_pack_list",
    {
      annotations: READ_ONLY,
      description: "List saved channel style packs with their sizes.",
      inputSchema: z.object({}).strict(),
      outputSchema: channelListSchema,
    },
    () =>
      run(() =>
        channelCall(
          headless,
          { operation: "channel_pack_list" },
          channelListSchema
        )
      )
  );
  server.registerTool(
    "channel_pack_get",
    {
      annotations: READ_ONLY,
      description:
        "Read a saved channel pack. Set asPackageJson to get portable JSON for channel_pack_import.",
      inputSchema: z
        .object({ asPackageJson: z.boolean().optional(), packId: id })
        .strict(),
      outputSchema: z.union([channelPackOutputSchema, channelPackExportSchema]),
    },
    ({ asPackageJson, packId }) =>
      run(async () => {
        const pack = await channelCall(
          headless,
          { operation: "channel_pack_get", packId },
          channelPackSchema
        );
        return asPackageJson
          ? {
              id: pack.id,
              packageJson: JSON.stringify(pack.package),
              version: pack.version,
            }
          : pack;
      })
  );
  server.registerTool(
    "channel_pack_capture",
    {
      annotations: WRITE,
      description:
        "Save selected project components, their fonts and slot defaults as a new channel pack. The project is not changed.",
      inputSchema: channelCaptureSchema,
      outputSchema: channelCaptureOutputSchema,
    },
    (capture) =>
      run(() =>
        channelCall(
          headless,
          { capture, operation: "channel_pack_capture" },
          channelCaptureOutputSchema.extend({ pack: channelPackSchema })
        )
      )
  );
  server.registerTool(
    "channel_pack_update",
    {
      annotations: WRITE,
      description:
        "Recapture an existing channel pack at its current version. Projects that used it are not changed.",
      inputSchema: z
        .object({
          capture: channelCaptureSchema,
          expectedVersion: integer,
          packId: id,
        })
        .strict(),
      outputSchema: channelCaptureOutputSchema,
    },
    (input) =>
      run(() =>
        channelCall(
          headless,
          { ...input, operation: "channel_pack_update" },
          channelCaptureOutputSchema.extend({ pack: channelPackSchema })
        )
      )
  );
  server.registerTool(
    "channel_pack_import",
    {
      annotations: WRITE,
      description:
        "Import portable channel pack JSON (max 8 MiB) under a new unique name.",
      inputSchema: z
        .object({ name: z.string(), packageJson: z.string() })
        .strict(),
      outputSchema: channelPackOutputSchema,
    },
    ({ name, packageJson }) =>
      run(() => {
        if (Buffer.byteLength(packageJson, "utf8") > 8 * 1024 * 1024) {
          throw new BridgeError(
            "INVALID_ARGUMENT",
            "Channel package exceeds 8 MiB"
          );
        }
        return channelCall(
          headless,
          { name, operation: "channel_pack_import", packageJson },
          channelPackSchema
        );
      })
  );
  server.registerTool(
    "channel_pack_apply",
    {
      annotations: WRITE,
      description:
        "Instantiate a pack's recipes into a project, or reapply them to components it created, as one undoable edit.",
      inputSchema: channelApplyInputSchema,
      outputSchema: channelApplyResultSchema,
    },
    (input) =>
      run(() =>
        channelCall(
          headless,
          {
            ...(input as Record<string, unknown>),
            operation: "channel_pack_apply",
          },
          channelApplyResultSchema
        )
      )
  );

  server.registerTool(
    "short_candidates_plan",
    {
      annotations: READ_ONLY,
      description: `Rank short-video candidates from an approved transcript of a managed audio/video asset. Deterministic and local; no project change. Up to ${PLANNING_LIMITS.candidates} candidates.`,
      inputSchema: shortPlanningInputSchema,
      outputSchema: shortPlanningSuccessSchema,
    },
    (input) =>
      run(async () => {
        try {
          return await new ShortCandidatePlanner(headless).plan(input);
        } catch (error) {
          throw planningError(error);
        }
      })
  );
};
