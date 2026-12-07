import { z } from "zod/v4";

import { BridgeError, type HeadlessClient } from "../headless";
import type { JobTaskContext } from "../jobs";
import { narrationFailure } from "../narration-blocks/workflow";
import {
  commitNarrationRepairResultSchema,
  narrationRepairPlanSchema,
} from "../narration-repair/transport";
import { NarrationRepairWorkflow } from "../narration-repair/workflow";
import {
  jobSchema,
  narrationRepairFitActionSchema,
  narrationRepairTimingPolicySchema,
} from "../schemas";
import type { SpeechApplicationService } from "../speech";
import {
  failure,
  READ_ONLY,
  type Server,
  type ServerDependencies,
  success,
  WRITE,
} from "./shared";

// #210 sentence repair over MCP. Thin adapters over NarrationRepairWorkflow;
// domain planning, timing and atomic accept stay in editor-core.

const integer = z.int().nonnegative();
const id = z.string().min(1);
const RESULTS_RETAINED = 32;

const failureBody = z
  .object({ code: z.string(), message: z.string(), retryable: z.boolean() })
  .strict();

const prepareResultSchema = z
  .object({
    durationMs: integer.optional(),
    error: failureBody.optional(),
    expiresAtMs: integer.optional(),
    jobId: id,
    plan: narrationRepairPlanSchema.optional(),
    repairId: id.optional(),
    reviewEndMs: integer.optional(),
    reviewStartMs: integer.optional(),
    status: z.enum(["running", "completed", "failed"]),
  })
  .strict();
type PrepareOutcome = Omit<z.infer<typeof prepareResultSchema>, "jobId">;

const previewOptionsSchema = z
  .object({
    contextAfterMs: z.int().min(0).max(10_000).optional(),
    contextBeforeMs: z.int().min(0).max(10_000).optional(),
    fps: z.int().min(1).max(120).optional(),
    includeAudio: z.boolean().optional(),
    resolution: z
      .union([
        z.enum(["540p", "720p", "project"]),
        z
          .object({
            height: z.int().positive().max(4320),
            width: z.int().positive().max(7680),
          })
          .strict(),
      ])
      .optional(),
  })
  .strict();

const prepareInputSchema = z
  .object({
    blockId: id,
    displayText: z.string().min(1).max(4096),
    expectedRevision: integer,
    fitAction: narrationRepairFitActionSchema.optional(),
    manifestId: id,
    preview: z.union([z.literal(false), previewOptionsSchema]).optional(),
    projectId: id,
    repairId: id.optional(),
    timingPolicy: narrationRepairTimingPolicySchema,
  })
  .strict();

interface RepairState {
  outcomes: Map<string, PrepareOutcome>;
  workflow: NarrationRepairWorkflow;
}

// HTTP transport may build one McpServer per request; repair sessions must
// outlive a single request, so state is keyed by the process-wide speech
// service rather than the server instance.
const STATES = new WeakMap<SpeechApplicationService, RepairState>();
const stateFor = (
  headless: HeadlessClient,
  speech: SpeechApplicationService
): RepairState => {
  let state = STATES.get(speech);
  if (!state) {
    state = {
      outcomes: new Map(),
      workflow: new NarrationRepairWorkflow(headless, speech),
    };
    STATES.set(speech, state);
  }
  return state;
};

const retain = (
  outcomes: Map<string, PrepareOutcome>,
  jobId: string,
  outcome: PrepareOutcome
) => {
  outcomes.delete(jobId);
  outcomes.set(jobId, outcome);
  while (outcomes.size > RESULTS_RETAINED) {
    const oldest = outcomes.keys().next().value;
    if (oldest === undefined) {
      break;
    }
    outcomes.delete(oldest);
  }
};

// Accept is one noncancellable core transaction awaited inside the call.
const inlineContext = (): JobTaskContext => ({
  markNonCancellable: () => {
    /* The call is awaited to settlement. */
  },
  onProgress: () => {
    /* Results are returned as the tool response. */
  },
  signal: new AbortController().signal,
});

export const registerNarrationRepairTools = (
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
    "narration_repair_prepare",
    {
      annotations: WRITE,
      description:
        "Re-voice one narration block with new wording using its pinned profile, plan keep_timing or ripple_owned_sequence, and (unless preview=false) render the affected range without committing. Poll job_get_status, read narration_repair_result, review artifactResource, then accept or discard. Pass repairId to replan at a newer revision without new synthesis.",
      inputSchema: prepareInputSchema,
      outputSchema: jobSchema,
    },
    (input) => {
      try {
        const { outcomes, workflow } = state();
        const job = jobs.startTask(
          input.preview === false ? "tts" : "preview_range",
          input.projectId,
          input.expectedRevision,
          async (context: JobTaskContext) => {
            const jobId = context.jobId ?? "";
            const result = await workflow.prepare(input, context);
            retain(outcomes, jobId, {
              durationMs: result.durationMs,
              expiresAtMs: result.expiresAtMs,
              plan: result.plan,
              repairId: result.repairId,
              status: "completed",
              ...("startMs" in result
                ? { reviewEndMs: result.endMs, reviewStartMs: result.startMs }
                : {}),
            });
            return "artifact" in result ? { artifact: result.artifact } : {};
          },
          (settlement) => {
            if (outcomes.get(settlement.job.jobId)?.status === "running") {
              retain(outcomes, settlement.job.jobId, {
                error: narrationFailure(settlement.error),
                status: "failed",
              });
            }
            return Promise.resolve();
          }
        );
        retain(outcomes, job.jobId, { status: "running" });
        return success(job);
      } catch (error) {
        return failure(error);
      }
    }
  );

  server.registerTool(
    "narration_repair_result",
    {
      annotations: READ_ONLY,
      description:
        "Read a narration_repair_prepare job outcome: repairId, impact plan (overflow, moved blocks, collisions, acceptable) and review range.",
      inputSchema: z.object({ jobId: id }).strict(),
      outputSchema: prepareResultSchema,
    },
    ({ jobId }) =>
      run(() => {
        const outcome = state().outcomes.get(jobId);
        if (!outcome) {
          throw new BridgeError(
            "JOB_NOT_FOUND",
            "Narration repair job outcome was not found"
          );
        }
        return Promise.resolve({ jobId, ...outcome });
      })
  );

  server.registerTool(
    "narration_repair_accept",
    {
      annotations: WRITE,
      description:
        "Accept an acceptable prepared repair at its planned revision as one revision and one undo step. Fails without change on a stale revision; replan with narration_repair_prepare and repairId.",
      inputSchema: z
        .object({ expectedRevision: integer, repairId: id })
        .strict(),
      outputSchema: commitNarrationRepairResultSchema
        .extend({ publicationUnknown: z.literal(false), repairId: id })
        .strict(),
    },
    ({ repairId, expectedRevision }) =>
      run(() =>
        state().workflow.accept(repairId, expectedRevision, inlineContext())
      )
  );

  server.registerTool(
    "narration_repair_discard",
    {
      annotations: WRITE,
      description:
        "Discard a prepared repair and its retained audio. The project is not changed.",
      inputSchema: z.object({ repairId: id }).strict(),
      outputSchema: z
        .object({ discarded: z.literal(true), repairId: id })
        .strict(),
    },
    ({ repairId }) => run(() => state().workflow.discard(repairId))
  );

  server.registerTool(
    "narration_repair_reconcile",
    {
      annotations: READ_ONLY,
      description:
        "After an uncertain accept, check the project for the exact repaired block. Never republishes.",
      inputSchema: z.object({ repairId: id }).strict(),
      outputSchema: z
        .object({
          publicationUnknown: z.boolean(),
          reconciled: z.boolean(),
          repairId: id,
          warnings: z.array(z.string()).optional(),
        })
        .strict(),
    },
    ({ repairId }) => run(() => state().workflow.reconcile(repairId))
  );
};
