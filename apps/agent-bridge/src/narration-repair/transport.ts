import { z } from "zod/v4";
import {
  artifactSchema,
  generatedAssetOriginSchema,
  narrationPreparedBlockSchema,
  narrationRepairFitActionSchema,
  narrationRepairTimingPolicySchema,
  resolvedAssetInputSchema,
  writeResultSchema,
} from "../schemas";

// Structural mirrors of the core repair DTOs. Domain validation stays in core.
const integer = z.int().nonnegative();

export const narrationRepairInputSchema = z.strictObject({
  blockId: z.string(),
  expectedRevision: integer,
  fitAction: narrationRepairFitActionSchema.optional(),
  manifestId: z.string(),
  projectId: z.string(),
  replacement: z.strictObject({
    durationMs: integer,
    origin: generatedAssetOriginSchema,
    path: z.string(),
    prepared: narrationPreparedBlockSchema,
    probe: resolvedAssetInputSchema.shape.probe.unwrap(),
  }),
  timingPolicy: narrationRepairTimingPolicySchema,
});

export const narrationRepairCollisionSchema = z.strictObject({
  blockingItemId: z.string().optional(),
  itemId: z.string().optional(),
  kind: z.enum(["overlap", "locked_track", "before_zero"]),
  trackId: z.string(),
});

export const narrationRepairPlanSchema = z.strictObject({
  acceptable: z.boolean(),
  affectedEndMs: integer,
  affectedStartMs: integer,
  blockId: z.string(),
  collisions: z.array(narrationRepairCollisionSchema),
  createdCaptionCount: integer,
  createdCueCount: integer,
  displayText: z.string(),
  durationMs: integer,
  expectedRevision: integer,
  fitAction: narrationRepairFitActionSchema.optional(),
  itemId: z.string(),
  manifestId: z.string(),
  movedBlocks: z.array(
    z.strictObject({
      blockId: z.string(),
      fromStartMs: integer,
      itemId: z.string(),
      toStartMs: integer,
    })
  ),
  movedCaptionIds: z.array(z.string()),
  movedCueIds: z.array(z.string()),
  overflowMs: integer,
  previousAssetId: z.string(),
  previousDisplayText: z.string(),
  previousDurationMs: integer,
  removedCaptionIds: z.array(z.string()),
  removedCueIds: z.array(z.string()),
  sourceSpan: z.strictObject({
    endScalar: integer,
    previousEndScalar: integer,
    startScalar: integer,
  }),
  startMs: integer,
  timingPolicy: narrationRepairTimingPolicySchema,
  trackId: z.string(),
  underflowMs: integer,
});

export const narrationRepairPreviewResultSchema = z.strictObject({
  artifact: artifactSchema,
  endMs: integer,
  plan: narrationRepairPlanSchema,
  startMs: integer,
});

export const commitNarrationRepairResultSchema = z.strictObject({
  assetId: z.string(),
  plan: narrationRepairPlanSchema,
  write: writeResultSchema,
});

export const narrationRepairRequestSchema = z.discriminatedUnion("operation", [
  z.strictObject({
    input: narrationRepairInputSchema,
    operation: z.literal("narration_repair_plan"),
  }),
  z.strictObject({
    contextAfterMs: integer.optional(),
    contextBeforeMs: integer.optional(),
    fps: z.int().min(1).max(120).optional(),
    includeAudio: z.boolean().optional(),
    input: narrationRepairInputSchema,
    operation: z.literal("narration_repair_preview"),
    resolution: z
      .union([
        z.enum(["540p", "720p", "project"]),
        z.strictObject({
          height: z.int().positive().max(4320),
          width: z.int().positive().max(7680),
        }),
      ])
      .optional(),
  }),
  z.strictObject({
    input: narrationRepairInputSchema,
    operation: z.literal("commit_narration_repair"),
  }),
]);
export type NarrationRepairRequest = z.infer<
  typeof narrationRepairRequestSchema
>;
