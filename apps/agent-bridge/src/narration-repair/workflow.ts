import { randomUUID } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import type { z } from "zod/v4";
import { BridgeError, type HeadlessClient } from "../headless";
import type { JobTaskContext } from "../jobs";
import { NarrationPublicationUnknownError } from "../narration-blocks/errors";
import {
  type narrationPreparedBlockSchema,
  type narrationRepairFitActionSchema,
  type narrationRepairTimingPolicySchema,
  projectStateSchema,
} from "../schemas";
import {
  prepareSpeechSegments,
  type SpeechApplicationService,
} from "../speech";
import {
  commitNarrationRepairResultSchema,
  type narrationRepairInputSchema,
  type narrationRepairPlanSchema,
  narrationRepairPreviewResultSchema,
  narrationRepairPlanSchema as planSchema,
} from "./transport";

type Prepared = z.infer<typeof narrationPreparedBlockSchema>;
type RepairInput = z.infer<typeof narrationRepairInputSchema>;
type Plan = z.infer<typeof narrationRepairPlanSchema>;
type TimingPolicy = z.infer<typeof narrationRepairTimingPolicySchema>;
type FitAction = z.infer<typeof narrationRepairFitActionSchema>;

export interface NarrationRepairPreviewOptions {
  contextAfterMs?: number | undefined;
  contextBeforeMs?: number | undefined;
  fps?: number | undefined;
  includeAudio?: boolean | undefined;
  resolution?:
    | "540p"
    | "720p"
    | "project"
    | { height: number; width: number }
    | undefined;
}

export interface NarrationRepairPrepareInput {
  blockId: string;
  displayText: string;
  expectedRevision: number;
  fitAction?: FitAction | undefined;
  manifestId: string;
  preview?: NarrationRepairPreviewOptions | false | undefined;
  projectId: string;
  /** Replan an existing session at a new revision without new inference. */
  repairId?: string | undefined;
  timingPolicy: TimingPolicy;
}

interface Session {
  blockId: string;
  durationMs: number;
  expected?: { plan: Plan; revision: number } | undefined;
  expiresAtMs: number;
  fitAction?: FitAction | undefined;
  manifestId: string;
  maxTextCharacters: number;
  prepared: Prepared;
  projectId: string;
  revision: number;
  state: "ready" | "quarantined";
  timingPolicy: TimingPolicy;
  token: string;
}

/** Bounded process-local repair sessions per bridge process. */
export const MAX_NARRATION_REPAIR_SESSIONS = 8;

const invalid = (message: string) =>
  new BridgeError("VALIDATION_FAILED", message);

const cancelled = (signal: AbortSignal, message: string) => {
  if (signal.aborted) {
    throw new BridgeError("JOB_CANCELLED", message);
  }
};

/**
 * Reviewed single-sentence narration repair (#210). Orchestrates provider
 * preflight, retained synthesis, core planning/preview and one atomic accept.
 * Domain semantics remain in editor-core.
 */
export class NarrationRepairWorkflow {
  readonly #headless: Pick<HeadlessClient, "call">;
  readonly #speech: SpeechApplicationService;
  readonly #sessions = new Map<string, Session>();

  constructor(
    headless: Pick<HeadlessClient, "call">,
    speech: SpeechApplicationService
  ) {
    this.#headless = headless;
    this.#speech = speech;
  }

  async #state(projectId: string) {
    return await this.#headless.call(
      { operation: "get_state", projectId },
      projectStateSchema
    );
  }

  async prepare(input: NarrationRepairPrepareInput, context: JobTaskContext) {
    let session: Session;
    let repairId: string;
    if (Buffer.byteLength(input.displayText, "utf8") > 4096) {
      // Known in advance: reject before any provider call.
      throw invalid("Replacement text exceeds 4096 UTF-8 bytes");
    }
    const { repairId: existing } = input;
    if (existing === undefined) {
      if (this.#sessions.size >= MAX_NARRATION_REPAIR_SESSIONS) {
        throw invalid(
          "At most eight narration repairs can be retained; accept or discard one first"
        );
      }
      const { project: state } = await this.#state(input.projectId);
      if (state.revision !== input.expectedRevision) {
        throw new BridgeError(
          "REVISION_CONFLICT",
          "Project revision changed; read state and prepare again"
        );
      }
      const manifest = state.narrationManifests.find(
        (m) => m.id === input.manifestId
      );
      const block = manifest?.blocks.find((b) => b.id === input.blockId);
      if (!(manifest && block)) {
        throw new BridgeError(
          "ITEM_NOT_FOUND",
          "Narration manifest or block was not found"
        );
      }
      // The block's pinned request is reused; only wording changes. Core
      // rejects any other difference and owns all wording/span validation.
      const request = { ...structuredClone(block.request) };
      request.text = input.displayText.trim();
      const planned = {
        displayText: input.displayText,
        endScalar: block.startScalar + Array.from(input.displayText).length,
        id: block.id,
        paragraph: block.paragraph,
        request,
        startScalar: block.startScalar,
      };
      const resolved = await this.#speech.prepareNarrationRequest(
        request,
        manifest.maxTextCharacters
      );
      cancelled(context.signal, "Narration repair was cancelled");
      const preview = await this.#speech.previewResolvedNarration(
        request,
        manifest.maxTextCharacters,
        context
      );
      repairId = randomUUID();
      session = {
        blockId: block.id,
        durationMs: preview.durationMs,
        expiresAtMs: preview.expiresAtMs,
        fitAction: input.fitAction,
        manifestId: manifest.id,
        maxTextCharacters: manifest.maxTextCharacters,
        prepared: {
          block: planned,
          spokenSegments: resolved.spokenSegments,
          spokenText: resolved.spokenText,
        },
        projectId: input.projectId,
        revision: input.expectedRevision,
        state: "ready",
        timingPolicy: input.timingPolicy,
        token: preview.token,
      };
      this.#sessions.set(repairId, session);
    } else {
      repairId = existing;
      session = this.#ready(repairId);
      if (
        session.projectId !== input.projectId ||
        session.manifestId !== input.manifestId ||
        session.blockId !== input.blockId ||
        session.prepared.block.displayText !== input.displayText
      ) {
        throw invalid(
          "A replan must keep the same project, block and replacement wording"
        );
      }
      session.revision = input.expectedRevision;
      session.timingPolicy = input.timingPolicy;
      session.fitAction = input.fitAction;
    }
    try {
      const reviewed = await this.#speech.inspectNarrationPreview(
        session.token,
        async (artifact) => {
          const request = this.#coreInput(session, artifact);
          cancelled(context.signal, "Narration repair was cancelled");
          if (input.preview === false) {
            return {
              plan: await this.#headless.call(
                { input: request, operation: "narration_repair_plan" },
                planSchema
              ),
            };
          }
          const options = input.preview ?? {};
          return await this.#headless.call(
            {
              input: request,
              operation: "narration_repair_preview",
              ...(options.contextBeforeMs === undefined
                ? {}
                : { contextBeforeMs: options.contextBeforeMs }),
              ...(options.contextAfterMs === undefined
                ? {}
                : { contextAfterMs: options.contextAfterMs }),
              ...(options.fps === undefined ? {} : { fps: options.fps }),
              ...(options.includeAudio === undefined
                ? {}
                : { includeAudio: options.includeAudio }),
              ...(options.resolution === undefined
                ? {}
                : { resolution: options.resolution }),
            },
            narrationRepairPreviewResultSchema,
            { onProgress: context.onProgress, signal: context.signal }
          );
        }
      );
      session.expected = { plan: reviewed.plan, revision: session.revision };
      return {
        ...reviewed,
        durationMs: session.durationMs,
        expiresAtMs: session.expiresAtMs,
        repairId,
      };
    } catch (error) {
      if (input.repairId === undefined) {
        // A failed first plan leaves nothing reusable to review.
        await this.discard(repairId).catch(() => undefined);
      }
      throw error;
    }
  }

  #ready(repairId: string) {
    const session = this.#sessions.get(repairId);
    if (!session) {
      throw new BridgeError(
        "GENERATED_ARTIFACT_NOT_FOUND",
        "Narration repair was not found or has expired"
      );
    }
    if (session.state !== "ready") {
      throw invalid(
        "Narration repair outcome is uncertain; reconcile before any other use"
      );
    }
    return session;
  }

  #coreInput(
    session: Session,
    artifact: Parameters<
      Parameters<SpeechApplicationService["inspectNarrationPreview"]>[1]
    >[0]
  ): RepairInput {
    if (
      !isDeepStrictEqual(
        artifact.generated.request,
        session.prepared.block.request
      )
    ) {
      throw invalid("Retained repair audio no longer matches its request");
    }
    const fresh = prepareSpeechSegments(artifact.generated.request);
    if (!isDeepStrictEqual(fresh, session.prepared.spokenSegments)) {
      throw invalid("Retained spoken preparation differs from the repair");
    }
    return {
      blockId: session.blockId,
      expectedRevision: session.revision,
      ...(session.fitAction === undefined
        ? {}
        : { fitAction: session.fitAction }),
      manifestId: session.manifestId,
      projectId: session.projectId,
      replacement: {
        durationMs: artifact.generated.durationMs,
        origin: artifact.origin,
        path: artifact.generated.outputPath,
        prepared: structuredClone(session.prepared),
        probe: {
          audioChannels: null,
          audioCodec: null,
          audioSampleRateHz: artifact.generated.sampleRateHz,
          durationMs: artifact.generated.durationMs,
          formatName: null,
          hasAudio: true,
          hasVideo: false,
          videoCodec: null,
          videoHeight: null,
          videoWidth: null,
        },
      },
      timingPolicy: session.timingPolicy,
    };
  }

  async accept(
    repairId: string,
    expectedRevision: number,
    context: JobTaskContext
  ) {
    const session = this.#ready(repairId);
    if (session.revision !== expectedRevision) {
      throw new BridgeError(
        "REVISION_CONFLICT",
        "Repair was planned at another revision; prepare again with repairId to replan"
      );
    }
    if (!session.expected?.plan.acceptable) {
      throw invalid(
        "Repair plan is not acceptable; resolve overflow or collisions and replan"
      );
    }
    try {
      const published = await this.#speech.withNarrationPreviews(
        [session.token],
        async ([artifact], beginPublication) => {
          if (!artifact) {
            throw invalid("Retained repair audio is missing");
          }
          const request = this.#coreInput(session, artifact);
          cancelled(context.signal, "Narration repair accept was cancelled");
          context.markNonCancellable();
          beginPublication();
          return await this.#headless.call(
            { input: request, operation: "commit_narration_repair" },
            commitNarrationRepairResultSchema
          );
        }
      );
      this.#sessions.delete(repairId);
      return {
        ...published.value,
        publicationUnknown: false,
        repairId,
        write: {
          ...published.value.write,
          warnings: [...published.value.write.warnings, ...published.warnings],
        },
      };
    } catch (error) {
      if (error instanceof NarrationPublicationUnknownError) {
        session.state = "quarantined";
      }
      throw error;
    }
  }

  /** Read-only: acknowledge an uncertain accept only on an exact match. */
  async reconcile(repairId: string) {
    const session = this.#sessions.get(repairId);
    if (session?.state !== "quarantined" || !session.expected) {
      throw invalid("Only an uncertain repair can be reconciled");
    }
    const { project: state } = await this.#state(session.projectId);
    const block = state.narrationManifests
      .find((m) => m.id === session.manifestId)
      ?.blocks.find((b) => b.id === session.blockId);
    const matched =
      block !== undefined &&
      block.displayText === session.prepared.block.displayText &&
      isDeepStrictEqual(block.request, session.prepared.block.request) &&
      block.binding.durationMs === session.durationMs &&
      block.repair?.previousAssetId === session.expected.plan.previousAssetId &&
      block.repair.timingPolicy === session.timingPolicy;
    if (!matched) {
      return { publicationUnknown: true, reconciled: false, repairId };
    }
    const warnings = await this.#speech.acknowledgeNarrationPreviews([
      session.token,
    ]);
    this.#sessions.delete(repairId);
    return { publicationUnknown: false, reconciled: true, repairId, warnings };
  }

  async discard(repairId: string) {
    const session = this.#sessions.get(repairId);
    if (!session) {
      throw new BridgeError(
        "GENERATED_ARTIFACT_NOT_FOUND",
        "Narration repair was not found or has expired"
      );
    }
    if (session.state === "quarantined") {
      throw invalid(
        "Narration repair outcome is uncertain; reconcile before discarding"
      );
    }
    this.#sessions.delete(repairId);
    await this.#speech.discardPreview(session.token).catch((error) => {
      if (
        !(
          error instanceof BridgeError &&
          error.code === "GENERATED_ARTIFACT_NOT_FOUND"
        )
      ) {
        throw error;
      }
    });
    return { discarded: true as const, repairId };
  }
}
