import { randomUUID } from "node:crypto";
import { isDeepStrictEqual } from "node:util";
import type { z } from "zod/v4";
import { BridgeError, type HeadlessClient } from "./headless";
import type { HeadlessRequest } from "./headless-contract";
import { isReportedCoreError } from "./headless-events";
import type { JobTaskContext } from "./jobs";
import { type Logger, NOOP_LOGGER } from "./logger";
import { assertNarrationJsonBudget } from "./narration-blocks/budget";
import { NarrationPublicationUnknownError } from "./narration-blocks/errors";
import {
  commitGeneratedAssetResultSchema,
  type generatedAssetOriginSchema,
  type narrationProfileApplicationSchema,
  type narrationProfileAttributionSchema,
  narrationProfileSchema,
  type narrationProfileSelectionSchema,
  type narrationProfileSettingsSchema,
  projectStateSchema,
  replaceGeneratedAssetResultSchema,
  resolvedNarrationRequestSchema,
  type schemas,
  speechAlignmentSchema,
  speechEstimateSchema,
  speechMarkerPolicySchema,
  speechPreviewResultSchema,
  speechRegenerateResultSchema,
  type speechSourceSchema,
  speechTextOptionsSchema,
  speechVoiceListSchema,
  ttsResultSchema,
  ttsStatusSchema,
} from "./schemas";

const WHITESPACE_PATTERN = /\s+/gu;

export interface SpeechSynthesisRequest {
  language: string;
  narrationProfile?: z.infer<typeof narrationProfileAttributionSchema>;
  speed: number;
  text: string;
  textOptions?: z.infer<typeof speechTextOptionsSchema>;
  voiceId: string;
}

export interface SpeechProviderEstimate {
  chunks: number;
  expectedDurationMs: number;
  maximumDurationMs: number;
  minimumDurationMs: number;
}

export interface SynthesizedSpeech {
  alignment?: z.infer<typeof speechAlignmentSchema>;
  durationMs: number;
  modelId: string;
  modelVersion: string | null;
  outputPath: string;
  providerId: string;
  request: SpeechSynthesisRequest;
  sampleRateHz: number;
}

export interface SpeechSynthesizer {
  cancel: () => void;
  cleanup: (path: string) => Promise<void>;
  close: () => Promise<void>;
  estimate?: (
    request: SpeechSynthesisRequest
  ) => Promise<SpeechProviderEstimate>;
  listVoices: () => Promise<z.infer<typeof speechVoiceListSchema>>;
  queueStatus: () => {
    active: number;
    concurrency: 1;
    fairness: "fifo";
    maxQueued: number;
    queued: number;
  };
  status: () => Promise<z.input<typeof ttsStatusSchema>>;
  synthesize: (
    request: SpeechSynthesisRequest,
    signal?: AbortSignal
  ) => Promise<SynthesizedSpeech>;
}

type GenerateAndInsertInput = z.infer<(typeof schemas)["ttsGenerateAndInsert"]>;
type SpeechSource = z.infer<typeof speechSourceSchema>;
type CommitGeneratedAsset = (
  request: Extract<HeadlessRequest, { operation: "commit_generated_asset" }>
) => Promise<z.infer<typeof commitGeneratedAssetResultSchema>>;
type ReplaceGeneratedAsset = (
  request: Extract<HeadlessRequest, { operation: "replace_generated_asset" }>
) => Promise<z.infer<typeof replaceGeneratedAssetResultSchema>>;

type RetainedCommit =
  | { input: GenerateAndInsertInput; type: "insert" }
  | {
      expectedRevision: number;
      itemId: string;
      projectId: string;
      type: "replace";
    };

interface RetainedArtifact {
  commit?: RetainedCommit;
  expiresAtMs: number;
  generated: SynthesizedSpeech;
  timer: ReturnType<typeof setTimeout>;
}

export class GeneratedArtifactConflictError extends BridgeError {
  readonly generatedArtifact: { expiresAtMs: number; token: string };

  constructor(
    token: string,
    expiresAtMs: number,
    message: string,
    cause: unknown
  ) {
    super("REVISION_CONFLICT", message, true, { cause });
    this.generatedArtifact = { expiresAtMs, token };
  }
}

export class SpeechApplicationService {
  readonly #artifacts = new Map<string, RetainedArtifact>();
  readonly #narrationHeld = new Map<
    string,
    "leased" | "quarantined" | "consumed"
  >();
  readonly #narrationActive = new Set<Promise<unknown>>();
  readonly #ordinaryConsuming = new Set<string>();
  readonly #artifactTtlMs: number;
  readonly #commitGeneratedAsset: CommitGeneratedAsset;
  readonly #headless: Pick<HeadlessClient, "call"> | undefined;
  readonly #logger: Logger;
  readonly #now: () => number;
  readonly #provider: SpeechSynthesizer;
  readonly #replaceGeneratedAsset: ReplaceGeneratedAsset | undefined;
  #closed = false;

  constructor(
    provider: SpeechSynthesizer,
    headlessOrCommit: Pick<HeadlessClient, "call"> | CommitGeneratedAsset,
    artifactTtlMs = 600_000,
    now: () => number = Date.now,
    logger: Logger = NOOP_LOGGER
  ) {
    this.#provider = provider;
    this.#artifactTtlMs = artifactTtlMs;
    this.#now = now;
    this.#logger = logger;
    this.#headless =
      typeof headlessOrCommit === "function" ? undefined : headlessOrCommit;
    this.#commitGeneratedAsset =
      typeof headlessOrCommit === "function"
        ? headlessOrCommit
        : async (request) =>
            await headlessOrCommit.call(
              request,
              commitGeneratedAssetResultSchema
            );
    this.#replaceGeneratedAsset =
      typeof headlessOrCommit === "function"
        ? undefined
        : async (request) =>
            await headlessOrCommit.call(
              request,
              replaceGeneratedAssetResultSchema
            );
  }

  #profileClient() {
    if (!this.#headless) {
      throw new BridgeError(
        "INTERNAL_ERROR",
        "Narration profile core transport is unavailable"
      );
    }
    return this.#headless;
  }

  async listNarrationProfiles() {
    return await this.#profileClient().call(
      { operation: "narration_profile_list" },
      narrationProfileSchema.array()
    );
  }

  async getNarrationProfile(profileId: string) {
    return await this.#profileClient().call(
      { operation: "narration_profile_get", profileId },
      narrationProfileSchema
    );
  }

  async createNarrationProfile(
    settings: z.infer<typeof narrationProfileSettingsSchema>
  ) {
    return await this.#profileClient().call(
      { operation: "narration_profile_create", settings },
      narrationProfileSchema
    );
  }

  async updateNarrationProfile(
    profileId: string,
    expectedVersion: number,
    settings: z.infer<typeof narrationProfileSettingsSchema>
  ) {
    return await this.#profileClient().call(
      {
        expectedVersion,
        operation: "narration_profile_update",
        profileId,
        settings,
      },
      narrationProfileSchema
    );
  }

  async applyNarrationProfile(
    application: z.infer<typeof narrationProfileApplicationSchema>
  ) {
    const status = await this.status();
    if (!status.ready) {
      throw new BridgeError(
        "TTS_UNAVAILABLE",
        `Speech provider ${status.providerId} is not ready; inspect tts_get_status`
      );
    }
    const resolved = await this.#profileClient().call(
      { application, operation: "narration_profile_resolve" },
      resolvedNarrationRequestSchema
    );
    const voices = speechVoiceListSchema.parse(
      await this.#provider.listVoices()
    );
    validateVoiceCatalog(status, voices);
    try {
      const request = resolveRequest(
        { ...resolved, voice: resolved.voiceId },
        status,
        voices
      );
      return {
        ...request,
        narrationProfile: resolved.narrationProfile,
        textOptions: resolved.textOptions,
      };
    } catch (error) {
      if (error instanceof BridgeError && error.code === "VALIDATION_FAILED") {
        // biome-ignore lint/style/useErrorCause: BridgeError takes ErrorOptions in its fourth argument.
        throw new BridgeError(
          "VALIDATION_FAILED",
          `${error.message}; inspect speech_list_voices and tts_get_status, then explicitly override or update the profile`,
          false,
          { cause: error }
        );
      }
      throw error;
    }
  }

  async #resolveProfile(input: {
    text: string;
    language?: string | undefined;
    voice?: string | undefined;
    speed?: number | undefined;
    textOptions?: z.infer<typeof speechTextOptionsSchema> | undefined;
    profile: z.infer<typeof narrationProfileSelectionSchema>;
  }) {
    return await this.applyNarrationProfile({
      expectedVersion: input.profile.version,
      profileId: input.profile.id,
      text: input.text,
      ...(input.language === undefined ? {} : { language: input.language }),
      ...(input.voice === undefined ? {} : { voiceId: input.voice }),
      ...(input.speed === undefined ? {} : { speed: input.speed }),
      ...(input.textOptions === undefined
        ? {}
        : { textOptions: input.textOptions }),
    });
  }

  async status() {
    this.#cleanupExpired();
    const parsed = ttsStatusSchema.safeParse(await this.#provider.status());
    if (!parsed.success) {
      throw new BridgeError(
        "TTS_INVALID_CAPABILITIES",
        "Speech provider returned invalid status metadata"
      );
    }
    const status = parsed.data;
    validateStatus(status);
    return { ...status, queue: this.#provider.queueStatus() };
  }

  async listVoices(language?: string) {
    const status = await this.status();
    const voices = speechVoiceListSchema.parse(
      await this.#provider.listVoices()
    );
    validateVoiceCatalog(status, voices);
    return language
      ? voices.filter((voice) => voice.language === language)
      : voices;
  }

  async estimate(source: SpeechSource) {
    this.#assertOpen();
    const status = await this.status();
    const request = await this.#resolveSource(source, status);
    return await this.#estimateResolved(request, status);
  }

  async #estimateResolved(
    request: SpeechSynthesisRequest,
    status: z.infer<typeof ttsStatusSchema>
  ) {
    const estimate = this.#provider.estimate
      ? await this.#provider.estimate(request)
      : defaultEstimate(request);
    return speechEstimateSchema.parse({
      characters: Array.from(request.text).length,
      chunks: estimate.chunks,
      cost: { amount: 0, billing: "local", currency: null },
      estimatedDurationMs: {
        expected: estimate.expectedDurationMs,
        maximum: estimate.maximumDurationMs,
        minimum: estimate.minimumDurationMs,
      },
      language: request.language,
      modelCached: status.modelCached,
      modelId: status.modelId,
      modelLoaded: status.modelLoaded,
      providerId: status.providerId,
      queue: this.#provider.queueStatus(),
      resources: status.resources,
      voice: request.voiceId,
    });
  }

  async preview(source: SpeechSource, context: JobTaskContext) {
    this.#assertOpen();
    const status = await this.status();
    const request = await this.#resolveSource(source, status);
    return await this.#previewResolved(request, status, context);
  }

  async #previewResolved(
    request: SpeechSynthesisRequest,
    status: z.infer<typeof ttsStatusSchema>,
    context: JobTaskContext
  ) {
    context.onProgress(0.05);
    let generated = await this.#synthesize(request, context);
    try {
      generated = snapshotSpeechAlignment(generated);
      validateSynthesis(status, request, generated);
      if (request.narrationProfile) {
        generated = { ...generated, request: structuredClone(request) };
      }
      const retained = this.#retain(generated);
      context.onProgress(1);
      return speechPreviewResultSchema.parse({
        durationMs: generated.durationMs,
        expiresAtMs: retained.expiresAtMs,
        language: request.language,
        modelId: generated.modelId,
        modelVersion: generated.modelVersion,
        providerId: generated.providerId,
        sampleRateHz: generated.sampleRateHz,
        token: retained.token,
        voice: request.voiceId,
      });
    } catch (error) {
      await this.#cleanupWithoutMasking(generated.outputPath);
      throw error;
    }
  }

  async prepareNarrationRequest(
    input: z.infer<typeof resolvedNarrationRequestSchema>,
    maxCharacters: number
  ) {
    this.#assertOpen();
    const request = resolvedNarrationRequestSchema.parse(input);
    assertNarrationJsonBudget(request, 131_072);
    const status = await this.status();
    if (!status.ready) {
      throw new BridgeError(
        "TTS_UNAVAILABLE",
        "Speech provider is not ready; inspect speech status"
      );
    }
    const voices = speechVoiceListSchema.parse(
      await this.#provider.listVoices()
    );
    validateVoiceCatalog(status, voices);
    const resolved = resolveRequest(
      { ...request, voice: request.voiceId },
      status,
      voices
    );
    const effective = {
      ...resolved,
      narrationProfile: structuredClone(request.narrationProfile),
      textOptions: structuredClone(request.textOptions),
    };
    if (!isDeepStrictEqual(effective, request)) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Narration request must retain its exact resolved trimmed settings"
      );
    }
    const segments = prepareSpeechSegments(effective);
    const spokenText = segments.join("\n");
    const limit = Math.min(
      4096,
      maxCharacters,
      status.limits.maxTextCharacters
    );
    if (
      !Number.isSafeInteger(maxCharacters) ||
      maxCharacters <= 0 ||
      maxCharacters > 4096 ||
      segments.length === 0 ||
      segments.length > 32 ||
      segments.some((segment) => !segment.trim()) ||
      Buffer.byteLength(spokenText, "utf8") > 4096 ||
      Array.from(spokenText).length > limit ||
      Buffer.byteLength(request.text, "utf8") > 4096 ||
      Array.from(request.text).length > limit
    ) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Narration resolved wording exceeds the block/provider budget or is blank"
      );
    }
    await this.#estimateResolved(effective, status);
    return { request: effective, spokenSegments: segments, spokenText };
  }

  async previewResolvedNarration(
    input: z.infer<typeof resolvedNarrationRequestSchema>,
    maxCharacters: number,
    context: JobTaskContext
  ) {
    if (this.#artifacts.size >= 128) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Narration retention is limited to128 tokens including cleanup debt"
      );
    }
    const prepared = await this.prepareNarrationRequest(input, maxCharacters);
    if (context.signal.aborted) {
      throw new BridgeError("JOB_CANCELLED", "Narration preview was cancelled");
    }
    return await this.#previewResolved(
      prepared.request,
      await this.status(),
      context
    );
  }

  async withNarrationPreviews<T>(
    tokens: readonly string[],
    publish: (
      artifacts: Array<{
        token: string;
        generated: SynthesizedSpeech;
        origin: z.infer<typeof generatedAssetOriginSchema>;
      }>,
      beginPublication: () => void
    ) => Promise<T>
  ): Promise<{ value: T; warnings: string[] }> {
    this.#assertOpen();
    if (
      tokens.length === 0 ||
      tokens.length > 32 ||
      new Set(tokens).size !== tokens.length
    ) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Narration requires 1..32 distinct complete preview tokens"
      );
    }
    const artifacts = tokens.map((token) => ({
      retained: this.#artifact(token),
      token,
    }));
    for (const { token, retained } of artifacts) {
      this.#narrationHeld.set(token, "leased");
      clearTimeout(retained.timer);
    }
    let publicationStarted = false;
    const work = (async () => {
      try {
        const value = await publish(
          artifacts.map(({ token, retained }) => ({
            generated: structuredClone(retained.generated),
            origin: this.#origin(structuredClone(retained.generated)),
            token,
          })),
          () => {
            publicationStarted = true;
          }
        );
        return { value, warnings: await this.#releaseNarration(tokens, true) };
      } catch (error) {
        const safe = !publicationStarted || isReportedCoreError(error);
        if (safe) {
          const warnings = await this.#releaseNarration(tokens, false);
          if (error !== null && typeof error === "object") {
            Object.assign(error, { cleanupWarnings: warnings });
          }
          throw error;
        }
        for (const token of tokens) {
          this.#narrationHeld.set(token, "quarantined");
        }
        // biome-ignore lint/style/useErrorCause: The typed wrapper forwards ErrorOptions to BridgeError.
        throw new NarrationPublicationUnknownError({ cause: error });
      }
    })();
    this.#narrationActive.add(work);
    try {
      return await work;
    } finally {
      this.#narrationActive.delete(work);
    }
  }

  /**
   * Lease one retained narration preview for read-only planning or review,
   * then restore its original retention. Never consumes the token.
   */
  async inspectNarrationPreview<T>(
    token: string,
    read: (artifact: {
      token: string;
      generated: SynthesizedSpeech;
      origin: z.infer<typeof generatedAssetOriginSchema>;
    }) => Promise<T>
  ): Promise<T> {
    this.#assertOpen();
    if (this.#narrationHeld.has(token)) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Narration preview is in use or awaiting reconciliation"
      );
    }
    const retained = this.#artifact(token);
    this.#narrationHeld.set(token, "leased");
    clearTimeout(retained.timer);
    const work = (async () => {
      try {
        return await read({
          generated: structuredClone(retained.generated),
          origin: this.#origin(structuredClone(retained.generated)),
          token,
        });
      } finally {
        await this.#releaseNarration([token], false);
      }
    })();
    this.#narrationActive.add(work);
    try {
      return await work;
    } finally {
      this.#narrationActive.delete(work);
    }
  }

  async acknowledgeNarrationPreviews(tokens: readonly string[]) {
    if (
      tokens.some((token) => this.#narrationHeld.get(token) !== "quarantined")
    ) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Only an uncertain complete group can be explicitly reconciled"
      );
    }
    return await this.#releaseNarration(tokens, true);
  }

  async abandonNarrationPreviews(tokens: readonly string[]) {
    await Promise.allSettled([...this.#narrationActive]);
    if (tokens.some((token) => this.#narrationHeld.get(token) === "leased")) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Narration publication is still active"
      );
    }
    return await this.#releaseNarration(tokens, true);
  }

  async #releaseNarration(tokens: readonly string[], consumed: boolean) {
    const warnings: string[] = [];
    for (const token of tokens) {
      this.#narrationHeld.delete(token);
      const artifact = this.#artifacts.get(token);
      if (!artifact) {
        continue;
      }
      if (consumed || artifact.expiresAtMs <= this.#now()) {
        this.#narrationHeld.set(token, "consumed");
        // biome-ignore lint/performance/noAwaitInLoops: Settle each retained artifact before releasing its ownership state.
        const warning = await this.#discardWithWarning(token, artifact);
        if (warning) {
          warnings.push(warning);
        } else {
          this.#narrationHeld.delete(token);
        }
      } else {
        artifact.timer = setTimeout(
          () => {
            this.#discard(token, artifact).catch(() => undefined);
          },
          Math.max(1, artifact.expiresAtMs - this.#now())
        );
        artifact.timer.unref();
      }
    }
    return warnings;
  }

  previewAudio(token: string) {
    const artifact = this.#artifact(token);
    return { mimeType: "audio/wav", path: artifact.generated.outputPath };
  }

  async discardPreview(token: string) {
    const artifact = this.#artifact(token);
    await this.#discard(token, artifact);
    return { discarded: true, token };
  }

  async commitPreview(
    token: string,
    projectId: string,
    expectedRevision: number,
    placement: z.infer<(typeof schemas)["speechCommitPreview"]>["placement"]
  ) {
    const artifact = this.#artifact(token);
    artifact.commit =
      placement.type === "insert"
        ? {
            input: {
              expectedRevision,
              projectId,
              startMs: placement.startMs,
              ...(placement.markerPolicy === undefined
                ? {}
                : {
                    markerPolicy: speechMarkerPolicySchema.parse(
                      placement.markerPolicy
                    ),
                  }),
              text: artifact.generated.request.text,
              textOptions: artifact.generated.request.textOptions,
              trackId: placement.trackId,
            },
            type: "insert",
          }
        : {
            expectedRevision,
            itemId: placement.itemId,
            projectId,
            type: "replace",
          };
    return await this.#commitRetained(token, artifact, expectedRevision);
  }

  async regenerate(
    input: z.infer<(typeof schemas)["speechRegenerate"]>,
    context: JobTaskContext
  ) {
    const status = await this.status();
    const request = await this.#resolveSource(
      { ...input, type: "item" },
      status
    );
    context.onProgress(0.05);
    let generated = await this.#synthesize(request, context);
    try {
      generated = snapshotSpeechAlignment(generated);
      validateSynthesis(status, request, generated);
      if (request.narrationProfile) {
        generated = { ...generated, request: structuredClone(request) };
      }
      context.markNonCancellable();
      const result = await this.#commitReplace(
        input.projectId,
        input.expectedRevision,
        input.itemId,
        generated
      );
      const cleanupWarning = await this.#cleanupWarning(generated.outputPath);
      return speechRegenerateResultSchema.parse({
        ...this.#speechResult(result, generated),
        replacedAssetId: result.replacedAssetId,
        warnings: cleanupWarning
          ? [...result.warnings, cleanupWarning]
          : result.warnings,
      });
    } catch (error) {
      if (error instanceof BridgeError && error.code === "REVISION_CONFLICT") {
        const retained = this.#retain(generated, {
          expectedRevision: input.expectedRevision,
          itemId: input.itemId,
          projectId: input.projectId,
          type: "replace",
        });
        // biome-ignore lint/style/useErrorCause: the domain constructor stores the cause.
        throw new GeneratedArtifactConflictError(
          retained.token,
          retained.expiresAtMs,
          error.message,
          error
        );
      }
      await this.#cleanupWithoutMasking(generated.outputPath);
      throw error;
    }
  }

  async generateAndInsert(
    submittedInput: GenerateAndInsertInput,
    context: JobTaskContext
  ) {
    this.#assertOpen();
    const input =
      submittedInput.markerPolicy === undefined
        ? submittedInput
        : {
            ...submittedInput,
            markerPolicy: speechMarkerPolicySchema.parse(
              submittedInput.markerPolicy
            ),
          };
    const status = await this.status();
    if (!status.ready) {
      throw new BridgeError(
        "TTS_UNAVAILABLE",
        `Speech provider ${status.providerId} is not ready`
      );
    }
    const voices = speechVoiceListSchema.parse(
      await this.#provider.listVoices()
    );
    validateVoiceCatalog(status, voices);
    const request = input.profile
      ? await this.#resolveProfile({ ...input, profile: input.profile })
      : resolveRequest(input, status, voices);

    context.onProgress(0.05);
    let generated = await this.#synthesize(request, context);
    try {
      generated = snapshotSpeechAlignment(generated);
      validateSynthesis(status, request, generated);
      if (request.narrationProfile) {
        generated = { ...generated, request: structuredClone(request) };
      }
      context.onProgress(0.7);
      if (context.signal.aborted) {
        throw new BridgeError(
          "JOB_CANCELLED",
          "Speech synthesis was cancelled",
          true
        );
      }
      context.markNonCancellable();
      const result = await this.#commit(input, generated);
      context.onProgress(0.95);
      const cleanupWarning = await this.#cleanupWarning(generated.outputPath);
      return cleanupWarning
        ? { ...result, warnings: [...result.warnings, cleanupWarning] }
        : result;
    } catch (error) {
      if (error instanceof BridgeError && error.code === "REVISION_CONFLICT") {
        const retained = this.#retain(generated, { input, type: "insert" });
        // biome-ignore lint/style/useErrorCause: the domain constructor stores the cause.
        throw new GeneratedArtifactConflictError(
          retained.token,
          retained.expiresAtMs,
          error.message,
          error
        );
      }
      await this.#cleanupWithoutMasking(generated.outputPath);
      throw error;
    }
  }

  async commitGeneratedArtifact(token: string, expectedRevision: number) {
    if (this.#narrationHeld.has(token) || this.#ordinaryConsuming.has(token)) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Preview is reserved or uncertain"
      );
    }
    this.#assertOpen();
    this.#cleanupExpired();
    const retained = this.#artifacts.get(token);
    if (!retained) {
      throw new BridgeError(
        "GENERATED_ARTIFACT_NOT_FOUND",
        "Generated speech artifact was not found or has expired"
      );
    }
    try {
      return await this.#commitRetained(token, retained, expectedRevision);
    } catch (error) {
      if (error instanceof BridgeError && error.code === "REVISION_CONFLICT") {
        throw error;
      }
      await this.#discard(token, retained);
      throw error;
    }
  }

  cancel() {
    this.#provider.cancel();
  }

  async closeNarration() {
    this.#closed = true;
    await Promise.allSettled([...this.#narrationActive]);
    const disposal = await Promise.allSettled(
      [...this.#artifacts].map(async ([token, artifact]) => {
        this.#narrationHeld.set(token, "consumed");
        const warning = await this.#discardWithWarning(token, artifact);
        if (!warning) {
          this.#narrationHeld.delete(token);
        }
        return warning;
      })
    );
    const errors: unknown[] = [];
    for (const result of disposal) {
      if (result.status === "rejected") {
        errors.push(result.reason);
      } else if (result.value) {
        errors.push(result.value);
      }
    }
    try {
      await this.#provider.close();
    } catch (error) {
      errors.push(error);
    }
    if (errors.length > 0) {
      throw new BridgeError(
        "INTERNAL_ERROR",
        "Narration preview/provider cleanup is unconfirmed",
        false,
        {
          cause: new AggregateError(
            errors,
            "Narration cleanup attempts failed"
          ),
        }
      );
    }
  }

  async close() {
    this.#closed = true;
    await Promise.allSettled([...this.#narrationActive]);
    this.#narrationHeld.clear();
    await Promise.allSettled(
      [...this.#artifacts].map(async ([token, artifact]) =>
        this.#discard(token, artifact)
      )
    );
    await this.#provider.close();
  }

  async #resolveSource(
    source: SpeechSource,
    status: z.infer<typeof ttsStatusSchema>
  ) {
    const voices = speechVoiceListSchema.parse(
      await this.#provider.listVoices()
    );
    validateVoiceCatalog(status, voices);
    if (source.type === "request") {
      return source.profile
        ? await this.#resolveProfile({ ...source, profile: source.profile })
        : resolveRequest(source, status, voices);
    }
    if (!this.#headless) {
      throw new BridgeError(
        "INTERNAL_ERROR",
        "Project state reader is unavailable"
      );
    }
    const state = await this.#headless.call(
      { operation: "get_state", projectId: source.projectId },
      projectStateSchema
    );
    const item = state.project.tracks
      .flatMap((track) => track.items)
      .find((candidate) => candidate.id === source.itemId);
    if (item?.type !== "media") {
      throw new BridgeError("ITEM_NOT_FOUND", "Speech item was not found");
    }
    const asset = state.project.assets.find(
      (candidate) => candidate.id === item.assetId
    );
    if (asset?.origin?.type !== "speech_synthesis") {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Item does not contain persisted speech intent"
      );
    }
    const persisted = asset.origin.generation.request;
    if (source.profile) {
      return await this.#resolveProfile({
        ...source,
        profile: source.profile,
        text: source.text ?? persisted.text,
      });
    }
    const resolved = resolveRequest(
      {
        language: source.language ?? persisted.language,
        speed: source.speed ?? persisted.speed,
        text: source.text ?? persisted.text,
        textOptions: source.textOptions ?? persisted.textOptions,
        voice: source.voice ?? persisted.voiceId,
      },
      status,
      voices
    );
    return {
      ...resolved,
      ...(persisted.narrationProfile
        ? { narrationProfile: structuredClone(persisted.narrationProfile) }
        : {}),
    };
  }

  #artifact(token: string) {
    if (this.#narrationHeld.has(token) || this.#ordinaryConsuming.has(token)) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Preview is reserved, uncertain or already consumed by a narration group"
      );
    }
    this.#cleanupExpired();
    const artifact = this.#artifacts.get(token);
    if (!artifact) {
      throw new BridgeError(
        "GENERATED_ARTIFACT_NOT_FOUND",
        "Generated speech artifact was not found or has expired"
      );
    }
    return artifact;
  }

  async #commitRetained(
    token: string,
    retained: RetainedArtifact,
    expectedRevision: number
  ) {
    if (this.#narrationHeld.has(token) || this.#ordinaryConsuming.has(token)) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Preview is already being consumed"
      );
    }
    this.#ordinaryConsuming.add(token);
    try {
      return await this.#commitRetainedOwned(token, retained, expectedRevision);
    } finally {
      this.#ordinaryConsuming.delete(token);
    }
  }

  async #commitRetainedOwned(
    token: string,
    retained: RetainedArtifact,
    expectedRevision: number
  ) {
    if (!retained.commit) {
      throw new BridgeError(
        "VALIDATION_FAILED",
        "Speech preview requires an insertion or replacement placement"
      );
    }
    try {
      const result =
        retained.commit.type === "insert"
          ? await this.#commit(
              { ...retained.commit.input, expectedRevision },
              retained.generated
            )
          : await this.#commitReplace(
              retained.commit.projectId,
              expectedRevision,
              retained.commit.itemId,
              retained.generated
            );
      const cleanupWarning = await this.#discardWithWarning(token, retained);
      return cleanupWarning
        ? { ...result, warnings: [...result.warnings, cleanupWarning] }
        : result;
    } catch (error) {
      if (error instanceof BridgeError && error.code === "REVISION_CONFLICT") {
        throw error;
      }
      await this.#discard(token, retained);
      throw error;
    }
  }

  async #commit(input: GenerateAndInsertInput, generated: SynthesizedSpeech) {
    const { request } = generated;
    const committed = await this.#commitGeneratedAsset({
      displayName: `speech-${request.voiceId}.wav`,
      expectedRevision: input.expectedRevision,
      operation: "commit_generated_asset",
      ...(input.markerPolicy === undefined
        ? {}
        : { markerPolicy: input.markerPolicy }),
      origin: this.#origin(generated),
      path: generated.outputPath,
      projectId: input.projectId,
      startMs: input.startMs,
      trackId: input.trackId,
    });
    return ttsResultSchema.parse(this.#speechResult(committed, generated));
  }

  async #commitReplace(
    projectId: string,
    expectedRevision: number,
    itemId: string,
    generated: SynthesizedSpeech
  ) {
    if (!this.#replaceGeneratedAsset) {
      throw new BridgeError(
        "INTERNAL_ERROR",
        "Speech replacement is unavailable"
      );
    }
    return await this.#replaceGeneratedAsset({
      expectedRevision,
      itemId,
      operation: "replace_generated_asset",
      origin: this.#origin(generated),
      path: generated.outputPath,
      projectId,
    });
  }

  #origin(generated: SynthesizedSpeech) {
    return {
      generation: {
        ...(generated.alignment === undefined
          ? {}
          : { alignment: generated.alignment }),
        generatedAtMs: this.#now(),
        modelId: generated.modelId,
        modelVersion: generated.modelVersion,
        providerId: generated.providerId,
        request: {
          ...generated.request,
          textOptions: speechTextOptionsSchema.parse(
            generated.request.textOptions ?? {}
          ),
        },
        sampleRateHz: generated.sampleRateHz,
      },
      type: "speech_synthesis" as const,
    };
  }

  #speechResult(
    committed: {
      assetId: string;
      itemId: string;
      revision: number;
      warnings: string[];
    },
    generated: SynthesizedSpeech
  ) {
    const { request } = generated;
    return {
      assetId: committed.assetId,
      durationMs: generated.durationMs,
      itemId: committed.itemId,
      language: request.language,
      modelId: generated.modelId,
      modelVersion: generated.modelVersion,
      providerId: generated.providerId,
      revision: committed.revision,
      voice: request.voiceId,
      warnings: committed.warnings,
    };
  }

  async #cleanupWarning(path: string): Promise<string | null> {
    try {
      await this.#provider.cleanup(path);
      this.#logger.debug("speech.cleanup.completed", {
        cleanupOutcome: "removed",
      });
      return null;
    } catch {
      this.#logger.warn("speech.cleanup.failed", {
        cleanupOutcome: "retry_on_shutdown",
        code: "TEMP_FILE_CLEANUP_FAILED",
      });
      return "TEMP_FILE_CLEANUP_FAILED";
    }
  }

  async #cleanupWithoutMasking(path: string) {
    try {
      await this.#provider.cleanup(path);
      this.#logger.debug("speech.cleanup.completed", {
        cleanupOutcome: "removed",
      });
    } catch {
      this.#logger.warn("speech.cleanup.failed", {
        cleanupOutcome: "retry_on_shutdown",
        code: "TEMP_FILE_CLEANUP_FAILED",
      });
      // The original operation error is authoritative; provider shutdown retries cleanup.
    }
  }

  async #synthesize(request: SpeechSynthesisRequest, context: JobTaskContext) {
    const startedAt = performance.now();
    const chunks = prepareSpeechSegments(request).length;
    this.#logger.info("speech.synthesis.started", {
      characters: Array.from(request.text).length,
      chunks,
      jobId: context.jobId,
      providerId: (await this.#provider.status()).providerId,
    });
    const { narrationProfile: _profile, ...providerRequest } =
      structuredClone(request);
    try {
      const generated = await this.#provider.synthesize(
        providerRequest,
        context.signal
      );
      this.#logger.info("speech.synthesis.completed", {
        characters: Array.from(request.text).length,
        chunks,
        jobId: context.jobId,
        providerId: generated.providerId,
        status: "completed",
        synthesisDurationMs: Math.round(performance.now() - startedAt),
      });
      return { ...generated, request: structuredClone(generated.request) };
    } catch (error) {
      this.#logger.error("speech.synthesis.failed", {
        code: error instanceof BridgeError ? error.code : "TTS_PROVIDER_FAILED",
        jobId: context.jobId,
        status: "failed",
        synthesisDurationMs: Math.round(performance.now() - startedAt),
      });
      throw error;
    }
  }

  async #discardWithWarning(token: string, artifact: RetainedArtifact) {
    if (this.#artifacts.get(token) !== artifact) {
      return null;
    }
    const warning = await this.#cleanupWarning(artifact.generated.outputPath);
    if (!warning) {
      this.#artifacts.delete(token);
      clearTimeout(artifact.timer);
    }
    return warning;
  }

  #retain(generated: SynthesizedSpeech, commit?: RetainedCommit) {
    const token = randomUUID();
    const expiresAtMs = this.#now() + this.#artifactTtlMs;
    const timer = setTimeout(() => {
      const artifact = this.#artifacts.get(token);
      if (artifact) {
        this.#discard(token, artifact).catch(() => undefined);
      }
    }, this.#artifactTtlMs);
    timer.unref();
    this.#artifacts.set(token, {
      ...(commit ? { commit } : {}),
      expiresAtMs,
      generated,
      timer,
    });
    return { expiresAtMs, token };
  }

  async #discard(token: string, artifact: RetainedArtifact) {
    if (this.#narrationHeld.has(token)) {
      return;
    }
    if (this.#artifacts.get(token) !== artifact) {
      return;
    }
    this.#artifacts.delete(token);
    clearTimeout(artifact.timer);
    await this.#provider.cleanup(artifact.generated.outputPath);
  }

  #cleanupExpired() {
    const now = this.#now();
    for (const [token, artifact] of this.#artifacts) {
      if (artifact.expiresAtMs <= now && !this.#narrationHeld.has(token)) {
        this.#discard(token, artifact).catch(() => undefined);
      }
    }
  }

  #assertOpen() {
    // biome-ignore lint/suspicious/noUnnecessaryConditions: lifecycle state mutates across calls.
    if (this.#isClosed()) {
      throw new BridgeError(
        "BRIDGE_SHUTTING_DOWN",
        "Speech service is shutting down",
        true
      );
    }
  }

  #isClosed() {
    return this.#closed;
  }
}

const resolveRequest = (
  input: {
    language?: string | undefined;
    speed?: number | undefined;
    text: string;
    textOptions?: z.input<typeof speechTextOptionsSchema> | undefined;
    voice?: string | undefined;
  },
  status: z.infer<typeof ttsStatusSchema>,
  voices: z.infer<typeof speechVoiceListSchema>
): SpeechSynthesisRequest => {
  const requestedLanguage = input.language;
  let voice: (typeof voices)[number] | undefined;
  if (input.voice) {
    voice = voices.find(
      (candidate) => candidate.id === input.voice && candidate.available
    );
  } else if (requestedLanguage) {
    voice = voices.find(
      (candidate) =>
        candidate.language === requestedLanguage &&
        candidate.isDefault &&
        candidate.available
    );
  } else {
    voice = voices.find(
      (candidate) =>
        candidate.id === status.defaultVoiceId && candidate.available
    );
  }
  if (!voice) {
    throw new BridgeError(
      "VALIDATION_FAILED",
      input.voice
        ? "Speech voice is not supported"
        : "Speech provider has no default voice for the requested language"
    );
  }
  const language = requestedLanguage ?? voice.language;
  if (voice.language !== language) {
    throw new BridgeError(
      "VALIDATION_FAILED",
      "Speech voice does not support the requested language"
    );
  }
  const speed = input.speed ?? status.defaultSpeed;
  const text = input.text.trim();
  if (Array.from(text).length > status.limits.maxTextCharacters) {
    throw new BridgeError(
      "VALIDATION_FAILED",
      `Speech text exceeds the provider limit of ${status.limits.maxTextCharacters} characters`
    );
  }
  if (speed < status.limits.minSpeed || speed > status.limits.maxSpeed) {
    throw new BridgeError(
      "VALIDATION_FAILED",
      `Speech speed must be between ${status.limits.minSpeed} and ${status.limits.maxSpeed}`
    );
  }
  return {
    language,
    speed,
    text,
    textOptions: speechTextOptionsSchema.parse(input.textOptions ?? {}),
    voiceId: voice.id,
  };
};

export const prepareSpeechSegments = (request: SpeechSynthesisRequest) => {
  const options = speechTextOptionsSchema.parse(request.textOptions ?? {});
  const { text: originalText } = request;
  let text = originalText;
  if (options.normalization === "basic") {
    text = text.normalize("NFC").replace(WHITESPACE_PATTERN, " ").trim();
  }
  for (const pronunciation of options.pronunciations) {
    text = text.split(pronunciation.term).join(pronunciation.spoken);
  }
  if (options.chunking === "none") {
    return [text];
  }
  const segments = [
    ...new Intl.Segmenter(request.language, {
      granularity: "sentence",
    }).segment(text),
  ]
    .map((segment) => segment.segment.trim())
    .filter(Boolean);
  return segments.length > 0 ? segments : [text];
};

const defaultEstimate = (
  request: SpeechSynthesisRequest
): SpeechProviderEstimate => {
  const segments = prepareSpeechSegments(request);
  const options = speechTextOptionsSchema.parse(request.textOptions ?? {});
  const characters = segments.reduce(
    (total, segment) => total + Array.from(segment).length,
    0
  );
  const expectedDurationMs = Math.max(
    1,
    Math.round(
      (characters / (15 * request.speed)) * 1000 +
        Math.max(0, segments.length - 1) * options.sentencePauseMs
    )
  );
  return {
    chunks: segments.length,
    expectedDurationMs,
    maximumDurationMs: Math.round(expectedDurationMs * 1.35),
    minimumDurationMs: Math.max(1, Math.round(expectedDurationMs * 0.75)),
  };
};

const validateStatus = (status: z.infer<typeof ttsStatusSchema>) => {
  const activeModel = status.models.find(
    (model) => model.id === status.modelId
  );
  if (
    !activeModel ||
    activeModel.sampleRateHz !== status.sampleRateHz ||
    activeModel.version !== status.modelVersion ||
    !status.devices.includes(status.device) ||
    !status.languages.includes(status.defaultLanguage) ||
    !status.voices.includes(status.defaultVoiceId)
  ) {
    throw new BridgeError(
      "TTS_INVALID_CAPABILITIES",
      "Speech provider returned inconsistent capabilities"
    );
  }
};

const validateVoiceCatalog = (
  status: z.infer<typeof ttsStatusSchema>,
  voices: z.infer<typeof speechVoiceListSchema>
) => {
  const advertised = [...status.voices].sort();
  const listed = voices.map((voice) => voice.id).sort();
  if (
    advertised.length !== listed.length ||
    advertised.some((voice, index) => voice !== listed[index]) ||
    voices.some(
      (voice) =>
        !status.languages.includes(voice.language) ||
        voice.providerId !== status.providerId ||
        voice.modelId !== status.modelId
    ) ||
    !voices.some(
      (voice) => voice.id === status.defaultVoiceId && voice.isDefault
    )
  ) {
    throw new BridgeError(
      "TTS_INVALID_CAPABILITIES",
      "Speech provider voice catalog does not match its status"
    );
  }
};

const validateSynthesis = (
  status: z.infer<typeof ttsStatusSchema>,
  request: SpeechSynthesisRequest,
  generated: SynthesizedSpeech
) => {
  const generatedOptions = speechTextOptionsSchema.safeParse(
    generated.request.textOptions ?? {}
  );
  const expectedOptions = speechTextOptionsSchema.safeParse(
    request.textOptions ?? {}
  );
  const profileOptionsMatch =
    !request.narrationProfile ||
    (generatedOptions.success &&
      expectedOptions.success &&
      JSON.stringify(generatedOptions.data) ===
        JSON.stringify(expectedOptions.data));
  if (
    !profileOptionsMatch ||
    generated.durationMs <= 0 ||
    generated.providerId !== status.providerId ||
    generated.modelId !== status.modelId ||
    generated.modelVersion !== status.modelVersion ||
    generated.sampleRateHz !== status.sampleRateHz ||
    generated.request.text !== request.text ||
    generated.request.language !== request.language ||
    generated.request.voiceId !== request.voiceId ||
    generated.request.speed !== request.speed
  ) {
    throw new BridgeError(
      "TTS_INVALID_OUTPUT",
      "Speech synthesis result does not match provider capabilities or request"
    );
  }
};

// Parse after receiving the owned artifact so every malformed result follows its
// existing cleanup path. Zod creates fresh nested objects and arrays.
function snapshotSpeechAlignment(
  generated: SynthesizedSpeech
): SynthesizedSpeech {
  if (generated.alignment === undefined) {
    return { ...generated };
  }
  const parsed = speechAlignmentSchema.safeParse(generated.alignment);
  if (!parsed.success) {
    throw new BridgeError(
      "TTS_INVALID_OUTPUT",
      "Speech provider returned malformed alignment provenance"
    );
  }
  return { ...generated, alignment: parsed.data };
}
