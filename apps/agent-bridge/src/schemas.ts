import { z } from "zod/v4";
import { artworkDerivationSchema } from "./artwork/contract";
import { BLEND_MODES } from "./blend-modes";
import { ffmpegSpawnSchema } from "./ffmpeg-spawn";
import { createNarrationModelSchemas } from "./narration-blocks/contract";
import { gridDescriptorSchema } from "./procedural-grids";
import { renderBudgetSchema } from "./render-budget";
import {
  repeaterDescriptorSchema,
  repeaterEditDescriptorSchema,
} from "./repeaters";
import { shapeFields, shapeGeometrySchema } from "./shape-items";
import { textPaintLayersSchema, textSpanSchema } from "./styled-text";
import { svgDocumentSchema } from "./svg-ingestion";
import {
  fontBindingSchema,
  fontCatalogSchema,
  fontStepsSchema,
} from "./text-layout";
import {
  paintSchema,
  strokeSchema,
  vectorPathSchema,
} from "./vector-primitives";

const id = z.string().min(1).max(128);
const milliseconds = z.int().nonnegative();
const positiveMilliseconds = z.int().positive();
const finite = z.number().finite();
export const motionBlurSchema = z.strictObject({
  sampleCount: z.int().min(1).max(16),
  shutterAngleDeg: finite.min(0).max(360),
});
export const compositionClipSchema = z.strictObject({
  type: z.literal("composition_bounds"),
});
export const mediaCropSchema = z.strictObject({
  height: finite.positive().max(1),
  width: finite.positive().max(1),
  x: finite.min(0).max(1),
  y: finite.min(0).max(1),
});
const effectColorSchema = z.strictObject({
  a: finite.min(0).max(1),
  b: finite.min(0).max(1),
  g: finite.min(0).max(1),
  r: finite.min(0).max(1),
});
export const visualEffectSchema = z.discriminatedUnion("type", [
  z.strictObject({
    id,
    radiusPx: finite.min(0).max(128),
    type: z.literal("gaussian_blur"),
  }),
  z.strictObject({
    color: effectColorSchema,
    id,
    intensity: finite.min(0).max(1),
    radiusPx: finite.min(0).max(128),
    type: z.literal("glow"),
  }),
  z.strictObject({
    color: effectColorSchema,
    id,
    type: z.literal("color_tint"),
  }),
  z.strictObject({
    amount: finite.min(0).max(1),
    id,
    type: z.literal("vignette"),
  }),
  z.strictObject({
    contrast: finite.min(0).max(2),
    exposureStops: finite.min(-8).max(8),
    id,
    saturation: finite.min(0).max(2),
    type: z.literal("color_adjustment"),
  }),
  z.strictObject({
    color: effectColorSchema,
    durationMs: z.int().min(1).max(60_000),
    id,
    intensity: finite.min(0).max(1),
    startMs: z.int().min(0).max(60_000),
    type: z.literal("screen_flash"),
  }),
  z.strictObject({
    color: effectColorSchema,
    count: z.int().min(0).max(256),
    id,
    lifetimeMs: z.int().min(1).max(60_000),
    radiusPx: finite.min(0).max(16),
    seed: z.int().min(0).max(4_294_967_295),
    speedPxPerSecond: finite.min(0).max(1024),
    type: z.literal("particle_overlay"),
  }),
]);
const markerIdentifier = z.string().regex(/^[A-Za-z][A-Za-z0-9_-]{0,127}$/);
const markerScope = z
  .string()
  .regex(/^(?:root|component:[A-Za-z0-9_-]{1,128})$/);
const audioBusScope = z
  .string()
  .regex(/^(?:root|component:@?[A-Za-z0-9_-]{1,128})$/);
const safeMilliseconds = z.int().nonnegative().max(Number.MAX_SAFE_INTEGER);
export const markerTimeExpressionSchema = z.strictObject({
  markerName: markerIdentifier,
  offsetMs: z.int().min(-Number.MAX_SAFE_INTEGER).max(Number.MAX_SAFE_INTEGER),
  type: z.literal("marker"),
});
export const timeExpressionSchema = z.discriminatedUnion("type", [
  z.strictObject({
    type: z.literal("milliseconds"),
    valueMs: safeMilliseconds,
  }),
  markerTimeExpressionSchema,
]);
export const markerSchema = z.strictObject({
  id: markerIdentifier,
  kind: z.literal("cue"),
  name: markerIdentifier,
  scope: markerScope,
  timeMs: safeMilliseconds,
});

export const parentReferenceSchema = z
  .object({ id, scope: z.string() })
  .strict();

export const publicErrorSchema = z
  .object({
    code: z.string(),
    failedStage: z.string().nullable().default(null),
    ffmpegExitCode: z.int().nullable().default(null),
    ffmpegSpawn: ffmpegSpawnSchema.optional(),
    ffmpegStderrExcerpt: z.string().nullable().default(null),
    message: z.string(),
    renderBudget: renderBudgetSchema.optional(),
    retryable: z.boolean(),
  })
  .strict();

export const projectRevisionSchema = z
  .object({ expectedRevision: z.int().nonnegative(), projectId: id })
  .strict();

export const timeRangeSchema = z
  .object({ endMs: milliseconds, startMs: milliseconds })
  .strict()
  .refine(
    (range) => range.startMs < range.endMs,
    "startMs must be less than endMs"
  );

export const transformSchema = z
  .object({
    opacity: finite.min(0).max(1),
    positionX: finite,
    positionY: finite,
    scale: finite.positive().max(100),
  })
  .strict();

export const transform2dSchema = z
  .object({
    anchor: z
      .object({ x: finite.min(0).max(1), y: finite.min(0).max(1) })
      .strict(),
    opacity: finite.min(0).max(1),
    position: z
      .object({ unit: z.enum(["pixels", "normalized"]), x: finite, y: finite })
      .strict(),
    rotationDeg: finite.min(-36_000).max(36_000),
    scaleX: finite.positive().max(100),
    scaleY: finite.positive().max(100),
    skewXDeg: finite.min(-80).max(80),
    skewYDeg: finite.min(-80).max(80),
  })
  .strict()
  .refine((value) => {
    const limit = value.position.unit === "pixels" ? 1_000_000 : 100;
    return (
      Math.abs(value.position.x) <= limit && Math.abs(value.position.y) <= limit
    );
  }, "Transform2D position exceeds its unit bounds");

// Structural reference only; core owns scoped DAG and managed media eligibility.
export const blendModeSchema = z.enum(BLEND_MODES);

export const matteReferenceSchema = z.strictObject({
  channel: z.enum(["alpha", "luma"]),
  sourceId: z
    .string()
    .min(1)
    .max(128)
    .refine(
      (value) => new TextEncoder().encode(value).length <= 128,
      "Matte source ID exceeds 128 UTF-8 bytes"
    ),
});

// Structural transport contract; core owns target eligibility, identity and aggregate budgets.
export const maskSchema = z.strictObject({
  channel: z.enum(["alpha", "luma"]),
  expansionPx: finite.min(-128).max(128),
  featherPx: finite.min(0).max(128),
  id: z
    .string()
    .min(1)
    .max(128)
    .refine(
      (value) => new TextEncoder().encode(value).length <= 128,
      "Mask ID exceeds 128 UTF-8 bytes"
    ),
  inverted: z.boolean(),
  operation: z.enum(["add", "subtract", "intersect", "exclude"]),
  source: z.strictObject({
    paint: paintSchema,
    path: vectorPathSchema,
    type: z.literal("path"),
  }),
  transform: transform2dSchema,
});
export const maskStackSchema = z.array(maskSchema).max(16);

export const audioSchema = z
  .object({
    fadeInMs: milliseconds,
    fadeOutMs: milliseconds,
    muted: z.boolean(),
    volume: finite.min(0).max(4),
  })
  .strict();

export const audioRoleSchema = z.enum([
  "unassigned",
  "voiceover",
  "music",
  "sound_effects",
]);

export const duckingSchema = z
  .object({
    attackMs: milliseconds.max(60_000),
    enabled: z.boolean(),
    gain: finite.min(0).max(1),
    releaseMs: milliseconds.max(60_000),
  })
  .strict();

const color = z.string().regex(/^#[0-9a-fA-F]{6}$/);

export const advancedTextLayoutSchema = z
  .object({
    backgroundCornerRadiusPx: finite.min(0).max(2160).default(0),
    bounds: z
      .object({
        heightPx: finite.min(1).max(4320).optional(),
        widthPx: finite.min(1).max(7680).optional(),
      })
      .strict()
      .optional(),
    fit: z.enum(["none", "shrink", "fit_width", "fit_box"]).default("none"),
    lineHeightPx: finite.min(1).max(4320).optional(),
    trackingPx: finite.min(0).max(1000).default(0),
    verticalAlignment: z.enum(["top", "center", "bottom"]).default("top"),
    wrap: z.enum(["none", "word", "cluster"]).default("word"),
  })
  .strict();

export const textLayoutDiagnosticSchema = z
  .object({
    contentHeightPx: finite.min(0),
    contentWidthPx: finite.min(0),
    itemId: z.string(),
    lineCount: z.int().min(1).max(4096),
    overflowX: z.boolean(),
    overflowY: z.boolean(),
    resolvedFontSize: z.int().min(1).max(1000),
  })
  .strict();

export const textStyleSchema = z
  .object({
    alignment: z.enum(["left", "center", "right"]).default("left"),
    anchor: z
      .enum([
        "top_left",
        "top_center",
        "top_right",
        "center_left",
        "center",
        "center_right",
        "bottom_left",
        "bottom_center",
        "bottom_right",
      ])
      .default("top_left"),
    backgroundColor: color.default("#000000"),
    backgroundOpacity: finite.min(0).max(1).default(0),
    layout: advancedTextLayoutSchema.optional(),
    lineSpacingPx: z.int().min(-4320).max(4320).default(0),
    outlineColor: color.default("#000000"),
    outlineWidthPx: z.int().min(0).max(100).default(0),
    padding: z
      .object({
        bottom: z.int().min(0).max(4320).default(0),
        left: z.int().min(0).max(4320).default(0),
        right: z.int().min(0).max(4320).default(0),
        top: z.int().min(0).max(4320).default(0),
      })
      .strict()
      .default({ bottom: 0, left: 0, right: 0, top: 0 }),
    paintLayers: textPaintLayersSchema.optional(),
    shadow: z
      .object({
        color: color.default("#000000"),
        offsetX: z.int().default(0),
        offsetY: z.int().default(0),
        opacity: finite.min(0).max(1).default(0),
      })
      .strict()
      .default({ color: "#000000", offsetX: 0, offsetY: 0, opacity: 0 }),
    wrapWidthPx: z.int().positive().max(7680).nullable().default(null),
  })
  .strict();

const DEFAULT_TEXT_STYLE = {
  alignment: "left" as const,
  anchor: "top_left" as const,
  backgroundColor: "#000000",
  backgroundOpacity: 0,
  lineSpacingPx: 0,
  outlineColor: "#000000",
  outlineWidthPx: 0,
  padding: { bottom: 0, left: 0, right: 0, top: 0 },
  shadow: { color: "#000000", offsetX: 0, offsetY: 0, opacity: 0 },
  wrapWidthPx: null,
};

const positionKeyframe = z
  .object({
    easing: z.enum(["hold", "linear", "ease_in", "ease_out", "ease_in_out"]),
    property: z.literal("position"),
    timeMs: milliseconds,
    value: z
      .object({ type: z.literal("position"), x: finite, y: finite })
      .strict(),
  })
  .strict();

const scalarKeyframe = z
  .object({
    easing: z.enum(["hold", "linear", "ease_in", "ease_out", "ease_in_out"]),
    property: z.enum(["scale", "opacity", "volume"]),
    timeMs: milliseconds,
    value: z.object({ type: z.literal("scalar"), value: finite }).strict(),
  })
  .strict();

export const keyframeSchema = z.discriminatedUnion("property", [
  positionKeyframe,
  scalarKeyframe,
]);

export const animationChannelPropertySchema = z.enum([
  "transform.position_x",
  "transform.position_y",
  "transform.scale_x",
  "transform.scale_y",
  "transform.rotation_deg",
  "transform.skew_x_deg",
  "transform.skew_y_deg",
  "transform.anchor_x",
  "transform.anchor_y",
  "transform.opacity",
  "media.crop_x",
  "media.crop_y",
  "media.crop_width",
  "media.crop_height",
  "media.source_position_ms",
  "media.playback_rate",
  "graphic.path_points",
  "graphic.path_trim",
  "graphic.fill_color",
  "graphic.stroke_color",
  "graphic.stroke_width",
  "graphic.gradient_stops",
  "effect.blur_radius",
  "effect.glow_radius",
  "effect.tint_color",
  "effect.vignette_amount",
  "effect.particle_amount",
  "audio.gain_db",
  "audio.pan",
  "mask.path_points",
  "mask.paint_color",
  "mask.gradient_stops",
  "mask.feather_px",
  "mask.expansion_px",
  "mask.transform.position_x",
  "mask.transform.position_y",
  "mask.transform.scale_x",
  "mask.transform.scale_y",
  "mask.transform.anchor_x",
  "mask.transform.anchor_y",
  "mask.transform.rotation_deg",
  "mask.transform.skew_x_deg",
  "mask.transform.skew_y_deg",
  "mask.transform.opacity",
]);

export const animationChannelValueSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("scalar"), value: finite }).strict(),
  z.object({ type: z.literal("point"), x: finite, y: finite }).strict(),
  z
    .object({
      a: finite,
      b: finite,
      g: finite,
      r: finite,
      type: z.literal("rgba"),
    })
    .strict(),
  z
    .object({
      points: z.array(z.object({ x: finite, y: finite }).strict()).max(4096),
      type: z.literal("path_points"),
    })
    .strict(),
  z
    .object({
      stops: z
        .array(
          z
            .object({
              color: z.tuple([finite, finite, finite, finite]),
              offset: finite,
            })
            .strict()
        )
        .max(32),
      type: z.literal("gradient_stops"),
    })
    .strict(),
]);

export const animationClockSchema = z.strictObject({
  offsetMs: z.int().min(-Number.MAX_SAFE_INTEGER).max(Number.MAX_SAFE_INTEGER),
  sourceDurationMs: positiveMilliseconds.max(Number.MAX_SAFE_INTEGER),
});

export const animationChannelSchema = z
  .object({
    clock: animationClockSchema.optional(),
    keyframes: z
      .array(
        z
          .object({
            curve: z.union([
              z.enum(["hold", "linear"]),
              z.discriminatedUnion("type", [
                z
                  .object({
                    type: z.literal("cubic_bezier"),
                    x1: finite.min(0).max(1),
                    x2: finite.min(0).max(1),
                    y1: finite.min(0).max(1),
                    y2: finite.min(0).max(1),
                  })
                  .strict(),
                z
                  .object({
                    damping: finite.min(0.01).max(1000),
                    initialVelocity: finite.min(-100).max(100),
                    mass: finite.min(0.01).max(100),
                    stiffness: finite.min(0.01).max(10_000),
                    type: z.literal("spring"),
                  })
                  .strict(),
              ]),
            ]),
            timeMs: milliseconds,
            value: animationChannelValueSchema,
          })
          .strict()
      )
      .max(1000),
    loop: z
      .object({
        iterations: z.union([
          z.int().min(1).max(10_000),
          z.literal("infinite"),
        ]),
        mode: z.enum(["repeat", "ping_pong"]),
      })
      .strict()
      .optional(),
    property: animationChannelPropertySchema,
    target: z
      .object({
        id,
        kind: z.enum([
          "graphic_geometry",
          "graphic_fill",
          "graphic_stroke",
          "effect",
          "mask",
        ]),
        scope: z.string().min(1),
      })
      .strict()
      .superRefine((target, context) => {
        if (
          target.kind === "mask" &&
          new TextEncoder().encode(target.id).length > 128
        ) {
          context.addIssue({
            code: "custom",
            message: "Mask target ID exceeds 128 UTF-8 bytes",
            path: ["id"],
          });
        }
      })
      .optional(),
  })
  .strict();

export const animationPresetPropertySchema = z.enum([
  "transform.position_x",
  "transform.position_y",
  "transform.scale_x",
  "transform.scale_y",
  "transform.opacity",
  "audio.gain_db",
]);
const scalarTweenParametersSchema = z
  .object({
    curve:
      animationChannelSchema.shape.keyframes.element.shape.curve.default(
        "linear"
      ),
    durationMs: positiveMilliseconds.max(Number.MAX_SAFE_INTEGER),
    from: finite,
    property: animationPresetPropertySchema,
    startMs: milliseconds.max(Number.MAX_SAFE_INTEGER),
    to: finite,
  })
  .strict();
const presetDuration = positiveMilliseconds.max(Number.MAX_SAFE_INTEGER);
const presetStart = milliseconds.max(Number.MAX_SAFE_INTEGER);
const presetIterations = z.union([
  z.int().min(1).max(10_000),
  z.literal("infinite"),
]);
const impactSlamParametersSchema = z.strictObject({
  centerX: finite,
  centerY: finite,
  durationMs: presetDuration,
  flashOpacity: finite,
  kind: z.literal("impact_slam"),
  motionBlur: motionBlurSchema,
  opacityFrom: finite,
  opacityTo: finite,
  scaleFrom: finite,
  scaleOvershoot: finite,
  scaleTo: finite,
  shakeAmplitudePx: finite,
  startMs: presetStart,
});
const slideLeftParametersSchema = z.strictObject({
  durationMs: presetDuration,
  kind: z.literal("slide_left"),
  positionFromX: finite,
  positionToX: finite,
  startMs: presetStart,
});
const scanParametersSchema = z.strictObject({
  durationMs: presetDuration,
  iterations: presetIterations.optional(),
  kind: z.literal("scan"),
  positionFromX: finite,
  positionToX: finite,
  startMs: presetStart,
});
const pulseParametersSchema = z.strictObject({
  durationMs: presetDuration,
  iterations: presetIterations.optional(),
  kind: z.literal("pulse"),
  scaleFrom: finite,
  scalePeak: finite,
  startMs: presetStart,
});
const radarExpandParametersSchema = z.strictObject({
  durationMs: presetDuration,
  iterations: presetIterations.optional(),
  kind: z.literal("radar_expand"),
  opacityPeak: finite,
  scaleFrom: finite,
  scaleTo: finite,
  startMs: presetStart,
});
export const animationPresetParametersSchema = z.union([
  scalarTweenParametersSchema,
  impactSlamParametersSchema,
  slideLeftParametersSchema,
  scanParametersSchema,
  pulseParametersSchema,
  radarExpandParametersSchema,
]);
const savedPresetParametersSchema = z.union([
  scalarTweenParametersSchema
    .extend({
      curve: animationChannelSchema.shape.keyframes.element.shape.curve,
    })
    .strict(),
  impactSlamParametersSchema,
  slideLeftParametersSchema,
  scanParametersSchema.extend({ iterations: presetIterations }),
  pulseParametersSchema.extend({ iterations: presetIterations }),
  radarExpandParametersSchema.extend({ iterations: presetIterations }),
]);
const animationPresetProvenanceSchema = z
  .object({
    compilerVersion: z.int().min(1).max(4_294_967_295),
    parameters: savedPresetParametersSchema,
    presetId: z.string().regex(/^[a-z][a-z0-9_]{0,63}$/),
    presetVersion: z.int().min(1).max(4_294_967_295),
  })
  .strict();
const animationPresetProvenanceMapSchema = z.partialRecord(
  animationPresetPropertySchema,
  animationPresetProvenanceSchema
);
export const animationPresetEditFields = {
  collisionPolicy: z.enum(["reject", "replace"]).default("reject"),
  itemId: id,
  parameters: animationPresetParametersSchema,
  presetId: z.string().regex(/^[a-z][a-z0-9_]{0,63}$/),
  presetVersion: z.int().min(1).max(4_294_967_295),
};

export const writeResultSchema = z
  .object({
    aliases: z.record(z.string(), id).default({}),
    changedIds: z.array(id),
    projectId: id,
    revision: z.int().nonnegative(),
    summary: z.string(),
    warnings: z.array(z.string()),
  })
  .strict();

export const pathDiagnosticSchema = z
  .object({
    error: z.string().nullable(),
    executable: z.boolean(),
    exists: z.boolean(),
    readable: z.boolean(),
    ready: z.boolean(),
    resolvedPath: z.string(),
    writable: z.boolean(),
  })
  .strict();

export const statusSchema = z
  .object({
    activeProjectId: id.nullable(),
    capabilities: z.array(z.string()),
    paths: z
      .object({
        allowedMediaDirectories: z.array(pathDiagnosticSchema),
        exportsDirectory: pathDiagnosticSchema,
        ffmpeg: pathDiagnosticSchema,
        ffprobe: pathDiagnosticSchema,
        generatedMediaDirectories: z.array(pathDiagnosticSchema),
        kokoro: z
          .object({
            modelDirectory: pathDiagnosticSchema,
            python: pathDiagnosticSchema,
            workDirectory: pathDiagnosticSchema,
            worker: pathDiagnosticSchema,
          })
          .strict(),
        projectsDirectory: pathDiagnosticSchema,
      })
      .strict(),
    projectSchemaVersion: z.literal(49).optional(),
    protocolVersion: z.literal(1),
    ready: z.boolean(),
    styledTextLayersVersion: z.literal(1).optional(),
    subsystems: z
      .object({
        editor: z
          .object({
            capabilities: z.array(z.string()),
            error: publicErrorSchema.nullable(),
            ready: z.boolean(),
          })
          .strict(),
        rendering: z
          .object({
            capabilities: z.array(z.string()),
            error: publicErrorSchema.nullable(),
            ready: z.boolean(),
          })
          .strict(),
        speech: z
          .object({
            capabilities: z.array(z.string()),
            error: publicErrorSchema.nullable(),
            modelId: id.nullable(),
            providerId: id.nullable(),
            queue: z
              .object({
                active: z.int().nonnegative(),
                concurrency: z.literal(1),
                fairness: z.literal("fifo"),
                maxQueued: z.int().positive(),
                queued: z.int().nonnegative(),
              })
              .strict()
              .nullable(),
            ready: z.boolean(),
          })
          .strict(),
        transcription: z
          .object({
            capabilities: z.array(z.string()),
            error: publicErrorSchema.nullable(),
            modelId: id.nullable(),
            providerId: id.nullable(),
            queue: z
              .object({
                active: z.int().nonnegative(),
                concurrency: z.literal(1),
                fairness: z.literal("fifo"),
                maxQueued: z.int().positive(),
                queued: z.int().nonnegative(),
              })
              .strict()
              .nullable(),
            ready: z.boolean(),
          })
          .strict(),
      })
      .strict(),
    textLayoutVersion: z.literal(2).optional(),
    version: z.string(),
  })
  .strict();

export const headlessStatusSchema = statusSchema
  .omit({ activeProjectId: true, paths: true, subsystems: true })
  .extend({
    subsystems: z
      .object({
        editor: z
          .object({
            capabilities: z.array(z.string()),
            error: publicErrorSchema.nullable(),
            ready: z.boolean(),
          })
          .strict(),
        rendering: z
          .object({
            capabilities: z.array(z.string()),
            error: publicErrorSchema.nullable(),
            ready: z.boolean(),
          })
          .strict(),
      })
      .strict(),
  })
  .strict();

export const artifactSchema = z
  .object({
    mimeType: z.string(),
    relativePath: z.string(),
    sizeBytes: z.int().positive(),
    textLayouts: z.array(textLayoutDiagnosticSchema).optional(),
    warnings: z.array(z.string()).default([]),
  })
  .strict();

// biome-ignore assist/source/useSortedKeys: Preserve independently reviewed required-field order and expanded contract digest.
export const audioAnalysisSummarySchema = z.strictObject({
  startMs: z.int().min(0).max(600_000),
  endMs: z.int().min(1).max(600_000),
  sampleRateHz: z.literal(48_000),
  channels: z.literal(2),
  frameCount: z.int().min(1).max(28_800_000),
  actualBinCount: z.int().min(1).max(4096),
  linearSamplePeak: finite.nonnegative(),
  samplePeakDbfs: finite.nullable(),
  integratedLufs: finite.nullable(),
  truePeakDbtp: finite.nullable(),
  loudnessRangeLu: finite.nonnegative(),
  thresholdLufs: finite,
});
// biome-ignore assist/source/useSortedKeys: Preserve independently reviewed required-field order and expanded contract digest.
const audioChannelStatisticsSchema = z.strictObject({
  min: finite,
  max: finite,
  rms: finite.nonnegative(),
});
// biome-ignore assist/source/useSortedKeys: Preserve independently reviewed required-field order and expanded contract digest.
export const audioWaveformBinSchema = z.strictObject({
  startFrame: z.int().min(0).max(28_800_000),
  endFrame: z.int().min(1).max(28_800_000),
  left: audioChannelStatisticsSchema,
  right: audioChannelStatisticsSchema,
});
// biome-ignore assist/source/useSortedKeys: Preserve independently reviewed required-field order and expanded contract digest.
export const audioAnalysisArtifactSchema = z.strictObject({
  version: z.literal(1),
  summary: audioAnalysisSummarySchema,
  bins: z.array(audioWaveformBinSchema).min(1).max(4096),
});
export const audioAnalysisResultSchema = z.strictObject({
  artifact: artifactSchema,
  summary: audioAnalysisSummarySchema,
});

export const speechVoiceIdSchema = id;

export const speechVoiceSchema = z
  .object({
    accent: z.string().min(1),
    available: z.boolean(),
    id: speechVoiceIdSchema,
    isDefault: z.boolean(),
    label: z.string().min(1),
    language: z.string().min(1),
    locale: z.string().min(1),
    modelId: id,
    previewSupported: z.boolean(),
    providerId: id,
  })
  .strict();

export const speechTextOptionsSchema = z
  .object({
    chunking: z.enum(["none", "sentence"]).default("sentence"),
    normalization: z.enum(["none", "basic"]).default("basic"),
    pronunciations: z
      .array(
        z
          .object({
            spoken: z
              .string()
              .trim()
              .min(1)
              .refine((value) => Array.from(value).length <= 256)
              .meta({ maxLength: 256 }),
            term: z
              .string()
              .trim()
              .min(1)
              .refine((value) => Array.from(value).length <= 128)
              .meta({ maxLength: 128 }),
          })
          .strict()
      )
      .max(100)
      .default([])
      .refine(
        (entries) =>
          new Set(entries.map((entry) => entry.term)).size === entries.length,
        "pronunciation terms must be unique"
      ),
    sentencePauseMs: z.int().min(0).max(5000).default(120),
  })
  .strict();

// Profile semantics (including scalar limits) are validated by editor-core.
export const narrationProfileSettingsSchema = z
  .object({
    language: z.string(),
    name: z.string(),
    speed: finite,
    textOptions: z
      .object({
        chunking: z.enum(["none", "sentence"]),
        normalization: z.enum(["none", "basic"]),
        pronunciations: z.array(
          z.object({ spoken: z.string(), term: z.string() }).strict()
        ),
        sentencePauseMs: z.int().nonnegative(),
      })
      .strict()
      .default({
        chunking: "sentence",
        normalization: "basic",
        pronunciations: [],
        sentencePauseMs: 120,
      }),
    voiceId: z.string(),
  })
  .strict();
export const narrationProfileAttributionSchema = z
  .object({
    id: z.string(),
    name: z.string(),
    version: z.int().positive(),
  })
  .strict();
export const narrationProfileSchema = z
  .object({
    id: z.string(),
    settings: narrationProfileSettingsSchema,
    version: z.int().positive(),
  })
  .strict();
export const narrationProfileSelectionSchema = z
  .object({
    id: z.string(),
    version: z.int().positive(),
  })
  .strict();
export const resolvedNarrationRequestSchema = z
  .object({
    language: z.string(),
    narrationProfile: narrationProfileAttributionSchema,
    speed: finite.positive(),
    text: z.string(),
    textOptions: narrationProfileSettingsSchema.shape.textOptions,
    voiceId: z.string(),
  })
  .strict();
export const narrationProfileApplicationSchema = z
  .object({
    expectedVersion: z.int().positive(),
    language: z.string().optional(),
    profileId: z.string(),
    speed: finite.optional(),
    text: z.string(),
    textOptions: narrationProfileSettingsSchema.shape.textOptions
      .removeDefault()
      .optional(),
    voiceId: z.string().optional(),
  })
  .strict();

export const speechResourcesSchema = z
  .object({
    execution: z.literal("local"),
    minimumLogicalCpus: z.int().positive(),
    minimumRamBytes: z.int().positive(),
    recommendedLogicalCpus: z.int().positive(),
    recommendedRamBytes: z.int().positive(),
  })
  .strict();

export const speechModelSchema = z
  .object({
    id,
    sampleRateHz: z.int().positive(),
    version: z.string().min(1).nullable(),
  })
  .strict();

export const speechLimitsSchema = z
  .object({
    maxSpeed: finite.positive(),
    maxTextCharacters: z.int().positive(),
    minSpeed: finite.positive(),
  })
  .strict()
  .refine((limits) => limits.minSpeed <= limits.maxSpeed);

export const speechTimestampSupportSchema = z
  .object({
    phoneme: z.boolean(),
    sentence: z.boolean(),
    word: z.boolean(),
  })
  .strict();

export const ttsStatusSchema = z
  .object({
    defaultLanguage: z.string().min(1),
    defaultSpeed: finite.positive(),
    defaultVoiceId: speechVoiceIdSchema,
    device: z.string().min(1),
    devices: z.array(z.string().min(1)).min(1),
    languages: z.array(z.string().min(1)).min(1),
    limits: speechLimitsSchema,
    modelCached: z.boolean(),
    modelId: id,
    modelLoaded: z.boolean(),
    models: z.array(speechModelSchema).min(1),
    modelVersion: z.string().min(1).nullable(),
    paths: z
      .object({
        modelDirectory: pathDiagnosticSchema,
        python: pathDiagnosticSchema,
        workDirectory: pathDiagnosticSchema,
        worker: pathDiagnosticSchema,
      })
      .strict()
      .optional(),
    providerId: id,
    queue: z
      .object({
        active: z.int().nonnegative(),
        concurrency: z.literal(1),
        fairness: z.literal("fifo"),
        maxQueued: z.int().positive(),
        queued: z.int().nonnegative(),
      })
      .strict()
      .optional(),
    ready: z.boolean(),
    resources: speechResourcesSchema,
    sampleRateHz: z.int().positive(),
    startupError: publicErrorSchema.nullable().optional(),
    timestampSupport: speechTimestampSupportSchema.default({
      phoneme: false,
      sentence: false,
      word: false,
    }),
    version: z.string(),
    voices: z.array(speechVoiceIdSchema).min(1),
  })
  .strict();

export const speechVoiceListSchema = z.array(speechVoiceSchema);
export const speechVoiceListResultSchema = z
  .object({ voices: speechVoiceListSchema })
  .strict();

export const synthesizedSpeechMetadataSchema = z
  .object({
    durationMs: positiveMilliseconds,
    language: z.string().min(1),
    modelId: id,
    modelVersion: z.string().min(1).nullable(),
    providerId: id,
    sampleRateHz: z.int().positive(),
    voiceId: speechVoiceIdSchema,
  })
  .strict();

export const ttsResultSchema = z
  .object({
    assetId: id,
    durationMs: positiveMilliseconds,
    itemId: id,
    language: z.string().min(1),
    modelId: id,
    modelVersion: z.string().min(1).nullable(),
    providerId: id,
    revision: z.int().nonnegative(),
    voice: speechVoiceIdSchema,
    warnings: z.array(z.string()),
  })
  .strict();

// Structural transport contract; asset-relative semantic bounds belong to editor-core.
export const speechTimedTextSchema = z
  .object({
    endMs: z.int().nonnegative(),
    startMs: z.int().nonnegative(),
    text: z.string(),
  })
  .strict();
export const speechMarkerPolicySchema = z.discriminatedUnion("type", [
  z.strictObject({ type: z.literal("none") }),
  z.strictObject({ type: z.literal("sentence") }),
  z.strictObject({
    indices: z.array(z.int().nonnegative()),
    type: z.literal("selected_word"),
  }),
  z.strictObject({ type: z.literal("all_word") }),
]);

const narrationModels = createNarrationModelSchemas(
  resolvedNarrationRequestSchema,
  speechMarkerPolicySchema
);
export const narrationPlanInputSchema = narrationModels.planInput;
export const narrationPlanSchema = narrationModels.plan;
export const narrationPreparedBlockSchema = narrationModels.prepared;
export const narrationManifestSchema = narrationModels.manifest;
export const narrationRepairTimingPolicySchema = narrationModels.timingPolicy;
export const narrationRepairFitActionSchema = narrationModels.fitAction;

export const speechAlignmentSchema = z
  .object({
    modelId: z.string().nullable(),
    modelVersion: z.string().nullable(),
    phonemes: z.array(speechTimedTextSchema),
    providerId: z.string(),
    quality: z.enum(["native", "forced", "estimated"]),
    sentences: z.array(speechTimedTextSchema),
    words: z.array(speechTimedTextSchema),
  })
  .strict();

export const generatedAssetOriginSchema = z.discriminatedUnion("type", [
  z
    .object({
      generation: z
        .object({
          alignment: speechAlignmentSchema.optional(),
          generatedAtMs: milliseconds,
          modelId: z.string(),
          modelVersion: z.string().nullable(),
          providerId: z.string(),
          request: z
            .object({
              language: z.string(),
              narrationProfile: narrationProfileAttributionSchema.optional(),
              speed: finite.positive(),
              text: z.string(),
              textOptions: speechTextOptionsSchema,
              voiceId: z.string(),
            })
            .strict(),
          sampleRateHz: z.int().positive(),
        })
        .strict(),
      type: z.literal("speech_synthesis"),
    })
    .strict(),
]);

export const commitGeneratedAssetResultSchema = z
  .object({
    assetId: id,
    itemId: id,
    projectId: id,
    revision: z.int().nonnegative(),
    summary: z.string(),
    warnings: z.array(z.string()),
  })
  .strict();

export const replaceGeneratedAssetResultSchema = z
  .object({
    assetId: id,
    itemId: id,
    projectId: id,
    replacedAssetId: id,
    revision: z.int().nonnegative(),
    summary: z.string(),
    warnings: z.array(z.string()),
  })
  .strict();

export const speechPreviewResultSchema = z
  .object({
    durationMs: positiveMilliseconds,
    expiresAtMs: milliseconds,
    language: z.string().min(1),
    modelId: id,
    modelVersion: z.string().min(1).nullable(),
    providerId: id,
    sampleRateHz: z.int().positive(),
    token: id,
    voice: speechVoiceIdSchema,
  })
  .strict();

export const speechRegenerateResultSchema = ttsResultSchema.extend({
  replacedAssetId: id,
});

export const speechEstimateSchema = z
  .object({
    characters: z.int().nonnegative(),
    chunks: z.int().positive(),
    cost: z
      .object({
        amount: z.literal(0),
        billing: z.literal("local"),
        currency: z.null(),
      })
      .strict(),
    estimatedDurationMs: z
      .object({
        expected: positiveMilliseconds,
        maximum: positiveMilliseconds,
        minimum: positiveMilliseconds,
      })
      .strict(),
    language: z.string().min(1),
    modelCached: z.boolean(),
    modelId: id,
    modelLoaded: z.boolean(),
    providerId: id,
    queue: z
      .object({
        active: z.int().nonnegative(),
        concurrency: z.literal(1),
        fairness: z.literal("fifo"),
        maxQueued: z.int().positive(),
        queued: z.int().nonnegative(),
      })
      .strict(),
    resources: speechResourcesSchema,
    voice: speechVoiceIdSchema,
  })
  .strict();

export const transcriptionWordSchema = z
  .object({
    confidence: finite.min(0).max(1).optional(),
    endMs: milliseconds,
    startMs: milliseconds,
    word: z.string().min(1),
  })
  .strict();

export const transcriptionSegmentSchema = z
  .object({
    confidence: finite.min(0).max(1).optional(),
    endMs: positiveMilliseconds,
    startMs: milliseconds,
    text: z.string().trim().min(1).max(4096),
    words: z.array(transcriptionWordSchema).optional(),
  })
  .strict()
  .refine((segment) => segment.startMs < segment.endMs);

export const knownTextAlignmentSupportSchema = z
  .object({
    maxDurationMs: positiveMilliseconds,
    maxTextBytes: z.int().positive(),
    phoneme: z.boolean(),
    sentence: z.boolean(),
    supported: z.boolean(),
    word: z.boolean(),
  })
  .strict();
export const UNSUPPORTED_KNOWN_TEXT_ALIGNMENT = {
  maxDurationMs: 30_000,
  maxTextBytes: 4096,
  phoneme: false,
  sentence: false,
  supported: false,
  word: false,
} as const;

export const transcriptionStatusSchema = z
  .object({
    computeType: z.literal("int8"),
    device: z.literal("cpu"),
    knownTextAlignment: knownTextAlignmentSupportSchema.default(
      UNSUPPORTED_KNOWN_TEXT_ALIGNMENT
    ),
    limits: z.object({ maxDurationMs: positiveMilliseconds }).strict(),
    modelCached: z.boolean(),
    modelId: id,
    modelLoaded: z.boolean(),
    modelVersion: z.string().min(1).nullable(),
    providerId: id,
    queue: z
      .object({
        active: z.int().nonnegative(),
        concurrency: z.literal(1),
        fairness: z.literal("fifo"),
        maxQueued: z.int().positive(),
        queued: z.int().nonnegative(),
      })
      .strict(),
    ready: z.boolean(),
    version: z.string().min(1),
  })
  .strict();

export const resolvedAssetInputSchema = z
  .object({
    assetId: id,
    contentHash: z
      .object({
        algorithm: z.literal("sha256"),
        digest: z.string().regex(/^[0-9a-f]{64}$/),
      })
      .strict()
      .nullable(),
    path: z.string().min(1),
    probe: z
      .object({
        audioChannels: z.int().positive().nullable(),
        audioCodec: z.string().nullable(),
        audioSampleRateHz: z.int().positive().nullable(),
        durationMs: milliseconds.nullable(),
        formatName: z.string().nullable(),
        hasAudio: z.boolean(),
        hasVideo: z.boolean(),
        videoCodec: z.string().nullable(),
        videoHeight: z.int().positive().nullable(),
        videoWidth: z.int().positive().nullable(),
      })
      .strict()
      .nullable(),
    projectId: id,
    revision: z.int().nonnegative(),
  })
  .strict();

export const transcriptionPreviewResultSchema = z
  .object({
    alignment: speechAlignmentSchema.optional(),
    assetId: id,
    baseRevision: z.int().nonnegative(),
    durationMs: positiveMilliseconds,
    expiresAtMs: milliseconds,
    language: z.string().min(1),
    modelId: id,
    modelVersion: z.string().min(1).nullable(),
    projectId: id,
    providerId: id,
    segments: z.array(transcriptionSegmentSchema).max(10_000),
    token: id,
  })
  .strict();

export const transcriptionEstimateSchema = z
  .object({
    cost: z
      .object({
        amount: z.literal(0),
        billing: z.literal("local"),
        currency: z.null(),
      })
      .strict(),
    durationMs: positiveMilliseconds,
    language: z.string().min(1).nullable(),
    modelCached: z.boolean(),
    modelId: id,
    providerId: id,
    queue: transcriptionStatusSchema.shape.queue,
  })
  .strict();

export const audioEventItemSchema = z.strictObject({
  busId: z.enum(["voiceover", "music", "sfx", "master"]),
  contentHash: z.strictObject({
    algorithm: z.literal("sha256"),
    digest: z.string().regex(/^[0-9a-f]{64}$/),
  }),
  defaultGainDb: finite.min(-120).max(24),
  event: id.regex(/^[A-Za-z][A-Za-z0-9_-]{0,127}$/),
  gainDb: finite.min(-120).max(24),
  variantIndex: z.int().min(0).max(31),
  variantSeed: z.int().min(0).max(Number.MAX_SAFE_INTEGER),
});

const audioEventInputFields = {
  at: timeExpressionSchema,
  durationMs: positiveMilliseconds.optional(),
  event: id,
  gainDb: finite.min(-120).max(24).optional(),
  scope: audioBusScope,
  trackId: id,
  variantSeed: z.int().min(0).max(Number.MAX_SAFE_INTEGER).optional(),
};

const mediaItemSchema = z
  .object({
    animationChannels: z.array(animationChannelSchema).max(64).optional(),
    animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
    assetId: id,
    audio: audioSchema,
    audioEvent: audioEventItemSchema.optional(),
    blendMode: blendModeSchema.optional(),
    clip: compositionClipSchema.optional(),
    crop: mediaCropSchema.optional(),
    durationMs: positiveMilliseconds,
    effects: z.array(visualEffectSchema).max(16).optional(),
    hidden: z.boolean(),
    id,
    keyframes: z.array(keyframeSchema),
    legacyAnimationClock: animationClockSchema.optional(),
    masks: maskStackSchema.optional(),
    matte: matteReferenceSchema.optional(),
    matteOnly: z.boolean().optional(),
    motionBlur: motionBlurSchema.optional(),
    parent: parentReferenceSchema.nullable().optional(),
    sourceInMs: milliseconds,
    stackOrder: z.int().nonnegative().max(4_294_967_295),
    startMs: milliseconds,
    startTime: markerTimeExpressionSchema.optional(),
    transform: transformSchema,
    transform2d: transform2dSchema.nullable().optional(),
    type: z.literal("media"),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
  })
  .strict();

const textItemSchema = z
  .object({
    animationChannels: z.array(animationChannelSchema).max(64).optional(),
    animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
    blendMode: blendModeSchema.optional(),
    clip: compositionClipSchema.optional(),
    color: z.string(),
    crop: mediaCropSchema.optional(),
    document: z.lazy(() => richTextDocumentSchema),
    durationMs: positiveMilliseconds,
    effects: z.array(visualEffectSchema).max(16).optional(),
    fontBinding: fontBindingSchema,
    fontFamily: z.string().nullable(),
    fontPath: z.string().nullable(),
    fontSize: z.int().positive(),
    hidden: z.boolean(),
    id,
    keyframes: z.array(keyframeSchema),
    legacyAnimationClock: animationClockSchema.optional(),
    masks: maskStackSchema.optional(),
    matte: matteReferenceSchema.optional(),
    matteOnly: z.boolean().optional(),
    motionBlur: motionBlurSchema.optional(),
    parent: parentReferenceSchema.nullable().optional(),
    stackOrder: z.int().nonnegative().max(4_294_967_295),
    startMs: milliseconds,
    startTime: markerTimeExpressionSchema.optional(),
    style: textStyleSchema,
    text: z.string(),
    transform: transformSchema,
    transform2d: transform2dSchema.nullable().optional(),
    type: z.literal("text"),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
  })
  .strict();

const solidColorItemSchema = z
  .object({
    animationChannels: z.array(animationChannelSchema).max(64).optional(),
    animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
    blendMode: blendModeSchema.optional(),
    clip: compositionClipSchema.optional(),
    color,
    crop: mediaCropSchema.optional(),
    durationMs: positiveMilliseconds,
    effects: z.array(visualEffectSchema).max(16).optional(),
    hidden: z.boolean(),
    id,
    keyframes: z.array(keyframeSchema),
    legacyAnimationClock: animationClockSchema.optional(),
    masks: maskStackSchema.optional(),
    matte: matteReferenceSchema.optional(),
    matteOnly: z.boolean().optional(),
    motionBlur: motionBlurSchema.optional(),
    parent: parentReferenceSchema.nullable().optional(),
    stackOrder: z.int().nonnegative().max(4_294_967_295),
    startMs: milliseconds,
    startTime: markerTimeExpressionSchema.optional(),
    transform: transformSchema,
    transform2d: transform2dSchema.nullable().optional(),
    type: z.literal("solid_color"),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
  })
  .strict();

const rectangleItemSchema = solidColorItemSchema
  .omit({ type: true })
  .extend({
    height: z.int().positive().max(4320),
    type: z.literal("rectangle"),
    width: z.int().positive().max(7680),
  })
  .strict();

const shapeItemSchema = solidColorItemSchema
  .omit({ color: true, type: true })
  .extend({ type: z.literal("shape"), ...shapeFields })
  .strict();

const svgItemSchema = solidColorItemSchema
  .omit({ color: true })
  .extend({ document: svgDocumentSchema, type: z.literal("svg") })
  .strict();
export const addSvgSchema = z.strictObject({
  durationMs: positiveMilliseconds,
  parent: parentReferenceSchema.nullable().optional(),
  startMs: milliseconds,
  svg: z.string(),
  trackId: id,
  transform2d: transform2dSchema.nullable().optional(),
});
const gridItemSchema = solidColorItemSchema
  .omit({ color: true })
  .extend({ grid: gridDescriptorSchema, type: z.literal("grid") })
  .strict();
export const addGridSchema = z.strictObject({
  durationMs: positiveMilliseconds,
  grid: gridDescriptorSchema,
  parent: parentReferenceSchema.nullable().optional(),
  startMs: milliseconds,
  trackId: id,
  transform2d: transform2dSchema.nullable().optional(),
});
const repeaterItemSchema = z.strictObject({
  animationChannels: z.array(animationChannelSchema).max(64).optional(),
  animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
  blendMode: z.literal("normal").optional(),
  clip: compositionClipSchema.optional(),
  crop: mediaCropSchema.optional(),
  durationMs: positiveMilliseconds,
  effects: z.array(visualEffectSchema).max(16).optional(),
  hidden: z.boolean(),
  id,
  legacyAnimationClock: animationClockSchema.optional(),
  masks: maskStackSchema.max(0).optional(),
  matte: z.never().optional(),
  matteOnly: z.literal(false).optional(),
  motionBlur: motionBlurSchema.optional(),
  parent: parentReferenceSchema.nullable().optional(),
  repeater: repeaterDescriptorSchema,
  stackOrder: z.int().nonnegative().max(4_294_967_295),
  startMs: milliseconds,
  startTime: markerTimeExpressionSchema.optional(),
  transform: transformSchema,
  transform2d: transform2dSchema.nullable().optional(),
  type: z.literal("repeater"),
  zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
});
export const addRepeaterSchema = z.strictObject({
  durationMs: positiveMilliseconds,
  repeater: repeaterDescriptorSchema,
  startMs: milliseconds,
  trackId: id,
});
export const addShapeSchema = z.strictObject({
  ...shapeFields,
  durationMs: positiveMilliseconds,
  parent: parentReferenceSchema.nullable().optional(),
  startMs: milliseconds,
  trackId: id,
  transform2d: transform2dSchema.nullable().optional(),
});

const captionWordSchema = z
  .object({
    confidence: finite.min(0).max(1).nullable(),
    endMs: milliseconds,
    startMs: milliseconds,
    word: z.string(),
  })
  .strict();

const captionItemSchema = z
  .object({
    animationChannels: z.array(animationChannelSchema).max(64).optional(),
    animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
    blendMode: blendModeSchema.optional(),
    clip: compositionClipSchema.optional(),
    crop: mediaCropSchema.optional(),
    durationMs: positiveMilliseconds,
    effects: z.array(visualEffectSchema).max(16).optional(),
    hidden: z.boolean(),
    id,
    legacyAnimationClock: animationClockSchema.optional(),
    masks: maskStackSchema.max(0).optional(),
    matte: z.never().optional(),
    matteOnly: z.literal(false).optional(),
    motionBlur: motionBlurSchema.optional(),
    parent: parentReferenceSchema.nullable().optional(),
    source: z
      .object({
        assetId: id,
        confidence: finite.min(0).max(1).nullable(),
        generatedAtMs: positiveMilliseconds,
        language: z.string().min(1),
        modelId: id,
        modelVersion: z.string().min(1).nullable(),
        originalText: z.string(),
        providerId: id,
        words: z.array(captionWordSchema),
      })
      .strict(),
    stackOrder: z.int().nonnegative().max(4_294_967_295),
    startMs: milliseconds,
    startTime: markerTimeExpressionSchema.optional(),
    style: z
      .object({
        backgroundColor: z.string().regex(/^#[0-9a-fA-F]{6}$/),
        bottomMarginPx: z.int().nonnegative(),
        color: z.string().regex(/^#[0-9a-fA-F]{6}$/),
        fontSize: z.int().positive().max(1000),
      })
      .strict(),
    text: z.string(),
    transform: transformSchema,
    transform2d: transform2dSchema.nullable().optional(),
    type: z.literal("caption"),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
  })
  .strict();

const transitionItemSchema = z
  .object({
    animationChannels: z.array(animationChannelSchema).max(64).optional(),
    animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
    blendMode: z.literal("normal").optional(),
    clip: compositionClipSchema.optional(),
    crop: mediaCropSchema.optional(),
    durationMs: positiveMilliseconds,
    effects: z.array(visualEffectSchema).max(16).optional(),
    fromItemId: id,
    hidden: z.boolean(),
    id,
    legacyAnimationClock: animationClockSchema.optional(),
    masks: maskStackSchema.max(0).optional(),
    matte: z.never().optional(),
    matteOnly: z.literal(false).optional(),
    motionBlur: motionBlurSchema.optional(),
    parent: parentReferenceSchema.nullable().optional(),
    stackOrder: z.int().nonnegative().max(4_294_967_295),
    startMs: milliseconds,
    startTime: markerTimeExpressionSchema.optional(),
    toItemId: id.nullable(),
    transform: transformSchema,
    transform2d: transform2dSchema.nullable().optional(),
    transitionType: z.enum(["fade", "crossfade"]),
    type: z.literal("transition"),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
  })
  .strict();

const baseTimelineItemSchema = z.discriminatedUnion("type", [
  z
    .object({
      animationChannels: z.array(animationChannelSchema).max(64).optional(),
      animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
      blendMode: z.literal("normal").optional(),
      clip: compositionClipSchema.optional(),
      crop: mediaCropSchema.optional(),
      durationMs: positiveMilliseconds,
      effects: z.array(visualEffectSchema).max(16).optional(),
      hidden: z.boolean(),
      id,
      legacyAnimationClock: animationClockSchema.optional(),
      masks: maskStackSchema.max(0).optional(),
      matte: z.never().optional(),
      matteOnly: z.literal(false).optional(),
      motionBlur: motionBlurSchema.optional(),
      parent: parentReferenceSchema.nullable().optional(),
      stackOrder: z.int().nonnegative().max(4_294_967_295),
      staggerMs: z.int().min(0).max(60_000).optional(),
      startMs: milliseconds,
      startTime: markerTimeExpressionSchema.optional(),
      transform: transformSchema,
      transform2d: transform2dSchema.nullable().optional(),
      type: z.literal("group"),
      zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
    })
    .strict(),
  mediaItemSchema,
  textItemSchema,
  solidColorItemSchema,
  rectangleItemSchema,
  shapeItemSchema,
  svgItemSchema,
  gridItemSchema,
  repeaterItemSchema,
  captionItemSchema,
  transitionItemSchema,
]);

const slotUnicode = z
  .string()
  .regex(/^(?:[^\uD800-\uDFFF]|[\uD800-\uDBFF][\uDC00-\uDFFF])*$/);
const slotColor = z.string().regex(/^#[0-9A-Fa-f]{6}$/);
// Check raw own keys before Zod can discard special names such as __proto__.
export const closedSlotRecord = <T extends z.ZodType>(
  schema: T,
  allowedKeys: readonly string[]
): z.ZodType<z.output<T>, z.input<T>> => {
  const allowed = new Set(allowedKeys);
  const { $schema: _dialect, ...metadata } = z.toJSONSchema(schema);
  return z
    .unknown()
    .check((ctx) => {
      const input = ctx.value;
      if (
        input !== null &&
        typeof input === "object" &&
        !Array.isArray(input)
      ) {
        const keys = Object.keys(input).filter((key) => !allowed.has(key));
        if (keys.length > 0) {
          ctx.issues.push({
            code: "unrecognized_keys",
            input: input as Record<string, unknown>,
            keys,
          });
          return;
        }
      }
      const result = schema.safeParse(input);
      if (result.success) {
        ctx.value = result.data;
      } else {
        for (const issue of result.error.issues) {
          ctx.issues.push({ ...issue, input: undefined });
        }
      }
    })
    .meta(metadata) as z.ZodType<z.output<T>, z.input<T>>;
};

const closedSlotObject = <T extends z.ZodRawShape>(shape: T) =>
  closedSlotRecord(z.object(shape).strict(), Object.keys(shape));

export const richTextDocumentSchema = closedSlotObject({
  runs: z
    .array(
      closedSlotObject({
        bold: z.boolean().optional(),
        color: slotColor.optional(),
        italic: z.boolean().optional(),
        text: slotUnicode,
      })
    )
    .min(1)
    .max(256),
  spans: z.array(textSpanSchema).max(256).optional(),
});

export const slotValueSchema = closedSlotRecord(
  z.discriminatedUnion("type", [
    z.object({ type: z.literal("text"), value: slotUnicode }).strict(),
    z
      .object({
        type: z.literal("rich_text"),
        value: richTextDocumentSchema,
      })
      .strict(),
    z.object({ type: z.literal("color"), value: slotColor }).strict(),
    z.object({ type: z.literal("number"), value: finite }).strict(),
    z.object({ type: z.literal("boolean"), value: z.boolean() }).strict(),
    z.object({ type: z.literal("enum"), value: slotUnicode }).strict(),
    z.object({ type: z.literal("duration"), value: milliseconds }).strict(),
    z
      .object({
        type: z.literal("asset"),
        value: closedSlotObject({
          id: z.string().regex(/^[A-Za-z0-9_-]{1,128}$/),
          kind: z.literal("asset"),
          scope: z.literal("project"),
        }),
      })
      .strict(),
  ]),
  ["type", "value"]
);
export const templateSlotSchema = closedSlotObject({
  binding: closedSlotObject({
    property: z.enum([
      "text.document",
      "text.color",
      "visual.opacity",
      "visual.hidden",
      "text.alignment",
      "item.durationMs",
      "media.asset",
      "shape.fill.color",
      "shape.stroke.color",
      "grid.dot.paint.color",
    ]),
    targetLayerId: z.string().regex(/^[A-Za-z0-9_-]{1,128}$/),
  }),
  constraints: closedSlotObject({
    assetKinds: z.array(z.enum(["image", "video", "audio"])).optional(),
    choices: z.array(slotUnicode).optional(),
    max: finite.optional(),
    maxLength: milliseconds.optional(),
    min: finite.optional(),
    minLength: milliseconds.optional(),
  }),
  defaultValue: slotValueSchema.optional(),
  id: z.string().regex(/^[A-Za-z0-9_-]{1,128}$/),
  kind: z.enum([
    "text",
    "rich_text",
    "color",
    "number",
    "boolean",
    "enum",
    "duration",
    "asset",
  ]),
  name: slotUnicode,
  required: z.boolean(),
});
// Describe the existing wire contract without using Zod's lossy record parser.
const { $schema: _slotSchemaDialect, ...slotValuesMetadata } = z.toJSONSchema(
  z.record(z.string(), slotValueSchema)
);
const slotValuesSchema = z
  .unknown()
  .check((ctx) => {
    const input = ctx.value;
    if (input === null || typeof input !== "object" || Array.isArray(input)) {
      ctx.issues.push({ code: "invalid_type", expected: "record", input });
      return;
    }
    const entries: [string, z.infer<typeof slotValueSchema>][] = [];
    for (const [key, value] of Object.entries(input)) {
      const result = slotValueSchema.safeParse(value);
      if (result.success) {
        entries.push([key, result.data]);
      } else {
        for (const issue of result.error.issues) {
          ctx.issues.push({
            ...issue,
            input: value,
            path: [key, ...issue.path],
          });
        }
      }
    }
    ctx.value = Object.fromEntries(entries);
  })
  .meta(slotValuesMetadata) as z.ZodType<
  Record<string, z.infer<typeof slotValueSchema>>
>;

export const componentInstanceSchema = z
  .object({
    animationChannels: z.array(animationChannelSchema).max(64).optional(),
    animationPresetProvenance: animationPresetProvenanceMapSchema.optional(),
    blendMode: z.literal("normal").optional(),
    clip: compositionClipSchema.optional(),
    componentId: id,
    crop: mediaCropSchema.optional(),
    durationMs: positiveMilliseconds,
    effects: z.array(visualEffectSchema).max(16).optional(),
    hidden: z.boolean(),
    id,
    legacyAnimationClock: animationClockSchema.optional(),
    masks: maskStackSchema.max(0).optional(),
    matte: z.never().optional(),
    matteOnly: z.literal(false).optional(),
    motionBlur: motionBlurSchema.optional(),
    parent: parentReferenceSchema.nullable().optional(),
    slotValues: slotValuesSchema,
    stackOrder: z.int().nonnegative().max(4_294_967_295),
    staggerMs: z.int().min(0).max(60_000).optional(),
    startMs: milliseconds,
    startTime: markerTimeExpressionSchema.optional(),
    timeScale: finite.positive(),
    transform: transformSchema,
    transform2d: transform2dSchema.nullable().optional(),
    trimStartMs: milliseconds,
    type: z.literal("component_instance"),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
  })
  .strict();
export const timelineItemSchema = z.discriminatedUnion("type", [
  ...baseTimelineItemSchema.options,
  componentInstanceSchema,
]);
export const instanceTimingSchema = z
  .object({
    componentId: id,
    durationMs: positiveMilliseconds,
    staggerMs: z.int().min(0).max(60_000).optional(),
    startMs: milliseconds,
    timeScale: finite.positive(),
    trimStartMs: milliseconds,
  })
  .strict();
export const addComponentInstanceSchema = instanceTimingSchema
  .extend({
    hidden: z.boolean().optional(),
    parent: parentReferenceSchema.nullable().optional(),
    slotValues: slotValuesSchema.optional(),
    trackId: id,
    transform: transformSchema.optional(),
    transform2d: transform2dSchema.nullable().optional(),
    zIndex: z.int().min(-2_147_483_648).max(2_147_483_647).optional(),
  })
  .strict();
export const componentInstanceDuplicateSchema = z
  .object({
    itemId: id,
    offsetMs: milliseconds,
    slotValues: slotValuesSchema.optional(),
  })
  .strict();

export const componentInstanceUpdateSchema = instanceTimingSchema
  .extend({
    itemId: id,
    slotValues: slotValuesSchema.optional(),
  })
  .strict();
export const componentTrackSchema = z
  .object({
    audioBusId: id.nullable().optional(),
    audioRole: audioRoleSchema.default("unassigned"),
    ducking: duckingSchema.nullable().default(null),
    hidden: z.boolean().default(false),
    id,
    items: z
      .array(
        z.discriminatedUnion("type", [
          componentInstanceSchema.extend({
            hidden: z.boolean().default(false),
            slotValues: slotValuesSchema.default({}),
            stackOrder: z.int().nonnegative().max(4_294_967_295).default(0),
            transform: transformSchema.default({
              opacity: 1,
              positionX: 0,
              positionY: 0,
              scale: 1,
            }),
            zIndex: z.int().min(-2_147_483_648).max(2_147_483_647).default(0),
          }),

          ...[
            timelineItemSchema.options[0],
            mediaItemSchema,
            textItemSchema.extend({
              document: richTextDocumentSchema.optional(),
              fontBinding: fontBindingSchema.optional(),
              fontFamily: z.string().nullable().default(null),
              fontPath: z.string().nullable().default(null),
              style: textStyleSchema.default(DEFAULT_TEXT_STYLE),
            }),
            solidColorItemSchema,
            rectangleItemSchema,
            shapeItemSchema,
            svgItemSchema,
            gridItemSchema,
            captionItemSchema.extend({
              source: captionItemSchema.shape.source.extend({
                confidence: finite.min(0).max(1).nullable().default(null),
                modelVersion: z.string().min(1).nullable().default(null),
                words: z.array(
                  captionWordSchema.extend({
                    confidence: finite.min(0).max(1).nullable().default(null),
                  })
                ),
              }),
            }),
            transitionItemSchema.extend({
              toItemId: id.nullable().default(null),
            }),
          ].map((item) =>
            item.extend({
              hidden: z.boolean().default(false),
              stackOrder: z.int().nonnegative().max(4_294_967_295).default(0),
              transform: transformSchema.default({
                opacity: 1,
                positionX: 0,
                positionY: 0,
                scale: 1,
              }),
              zIndex: z.int().min(-2_147_483_648).max(2_147_483_647).default(0),
            })
          ),
        ])
      )
      .max(4096),
    locked: z.boolean().default(false),
    muted: z.boolean().default(false),
    name: z.string(),
    trackType: z.enum(["video", "overlay", "audio", "caption"]),
  })
  .strict();
export const componentFieldsSchema = z
  .object({
    durationMs: positiveMilliseconds,
    height: z.int().min(1).max(4320),
    name: z.string().min(1).max(4096),
    slots: z.array(templateSlotSchema).max(128).optional(),
    tracks: z.array(componentTrackSchema).max(4096),
    width: z.int().min(1).max(7680),
  })
  .strict();
export const componentDefinitionSchema = componentFieldsSchema
  .extend({
    id,
    markers: z.array(markerSchema).max(4096),
    slots: z.array(templateSlotSchema).max(128),
    tracks: z
      .array(
        componentTrackSchema.extend({
          items: z
            .array(
              z.discriminatedUnion("type", [
                componentTrackSchema.shape.items.element.options[0].extend({
                  slotValues: slotValuesSchema,
                }),
                ...componentTrackSchema.shape.items.element.options
                  .slice(1)
                  .map((item) =>
                    item.shape.type.value === "text"
                      ? item.extend({ document: richTextDocumentSchema })
                      : item
                  ),
              ])
            )
            .max(4096),
        })
      )
      .max(4096),
  })
  .strict();

export const projectSummarySchema = z
  .object({
    durationMs: milliseconds,
    id,
    name: z.string(),
    revision: z.int().nonnegative(),
    settings: z
      .object({
        fps: z.int().positive(),
        height: z.int().positive(),
        width: z.int().positive(),
      })
      .strict(),
    updatedAtMs: milliseconds,
  })
  .strict();

export const projectListSchema = z.array(projectSummarySchema);

const soundEventInputFields = {
  busId: id,
  defaultGainDb: finite.min(-120).max(24),
  event: id,
  variantAssetIds: z.array(id).min(1).max(32),
  variantSeed: z.int().min(0).max(Number.MAX_SAFE_INTEGER),
};

export const soundEventDefinitionSchema = z.strictObject({
  ...soundEventInputFields,
  event: id.regex(/^[A-Za-z][A-Za-z0-9_-]{0,127}$/),
  variantAssetIds: z
    .array(id.regex(/^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/))
    .min(1)
    .max(32),
});

export const audioBusDuckingSchema = z.strictObject({
  attackMs: z.int().min(0).max(2000),
  enabled: z.boolean(),
  gain: finite.min(0).max(1),
  releaseMs: z.int().min(0).max(9000),
  sourceBusId: id,
});

export const masterNormalizationSchema = z.strictObject({
  enabled: z.boolean(),
  targetIntegratedLufs: finite.min(-70).max(-5),
  targetLoudnessRangeLu: finite.min(1).max(50),
  targetTruePeakDbtp: finite.min(-9).max(0),
});

export const audioBusDspSchema = z.strictObject({
  compressor: z
    .strictObject({
      attackMs: finite.min(0.01).max(2000),
      makeupGainDb: finite.min(0).max(24),
      ratio: finite.min(1).max(20),
      releaseMs: finite.min(0.01).max(9000),
      thresholdDb: finite.min(-60).max(0),
    })
    .nullable(),
  eq: z
    .array(
      z.strictObject({
        frequencyHz: finite.min(20).max(20_000),
        gainDb: finite.min(-24).max(24),
        q: finite.min(0.1).max(10),
      })
    )
    .max(8),
  gainDb: finite.min(-120).max(24),
  pan: finite.min(-1).max(1),
});

export const audioBusSchema = z.strictObject({
  dsp: audioBusDspSchema.optional(),
  ducking: audioBusDuckingSchema.optional(),
  id,
  outputBusId: id.nullable(),
});

export const projectStateSchema = z
  .object({
    durationMs: milliseconds,
    project: z
      .object({
        assets: z.array(
          z
            .object({
              artworkDerivation: artworkDerivationSchema.optional(),
              contentHash: z
                .object({
                  algorithm: z.literal("sha256"),
                  digest: z.string().regex(/^[0-9a-f]{64}$/),
                })
                .strict(),
              durationMs: milliseconds.nullable(),
              fileName: z.string(),
              hasAudio: z.boolean(),
              id,
              mediaType: z.enum(["image", "video", "audio"]),
              origin: generatedAssetOriginSchema.nullable(),
              probe: z
                .object({
                  audioChannels: z.int().positive().nullable(),
                  audioCodec: z.string().nullable(),
                  audioSampleRateHz: z.int().positive().nullable(),
                  durationMs: milliseconds.nullable(),
                  formatName: z.string().nullable(),
                  hasAudio: z.boolean(),
                  hasVideo: z.boolean(),
                  videoCodec: z.string().nullable(),
                  videoHeight: z.int().positive().nullable(),
                  videoWidth: z.int().positive().nullable(),
                })
                .strict(),
              projectRelativePath: z.string(),
              sizeBytes: z.int().nonnegative(),
            })
            .strict()
        ),
        audioBuses: z.array(audioBusSchema),
        components: z.array(componentDefinitionSchema).max(512),
        createdAtMs: milliseconds,
        fonts: fontCatalogSchema,
        id,
        markers: z.array(markerSchema).max(4096),
        name: z.string(),
        narrationManifests: z.array(narrationManifestSchema).max(32),
        revision: z.int().nonnegative(),
        schemaVersion: z.literal(49),
        settings: z
          .object({
            fps: z.int().positive(),
            height: z.int().positive(),
            width: z.int().positive(),
          })
          .strict(),
        soundDefinitions: z.array(soundEventDefinitionSchema).max(512),
        tracks: z.array(
          z
            .object({
              audioBusId: id.nullable().optional(),
              audioRole: audioRoleSchema,
              ducking: duckingSchema.nullable(),
              hidden: z.boolean(),
              id,
              items: z.array(timelineItemSchema),
              locked: z.boolean(),
              muted: z.boolean(),
              name: z.string(),
              trackType: z.enum(["video", "overlay", "audio", "caption"]),
            })
            .strict()
        ),
        updatedAtMs: milliseconds,
      })
      .extend({ masterNormalization: masterNormalizationSchema.optional() })
      .strict(),
  })
  .strict();

const speechOverridesSchema = z
  .object({
    language: z.string().min(1).optional(),
    profile: narrationProfileSelectionSchema.optional(),
    speed: finite.positive().optional(),
    text: z.string().trim().min(1).max(5000).optional(),
    textOptions: speechTextOptionsSchema.optional(),
    voice: speechVoiceIdSchema.optional(),
  })
  .strict();

export const speechSourceSchema = z.discriminatedUnion("type", [
  z
    .object({
      language: z.string().min(1).optional(),
      profile: narrationProfileSelectionSchema.optional(),
      speed: finite.positive().optional(),
      text: z.string().trim().min(1).max(5000),
      textOptions: speechTextOptionsSchema.optional(),
      type: z.literal("request"),
      voice: speechVoiceIdSchema.optional(),
    })
    .strict(),
  speechOverridesSchema
    .extend({ itemId: id, projectId: id, type: z.literal("item") })
    .strict(),
]);

export const artifactResourceSchema = z
  .object({
    expiresAtMs: milliseconds.nullable(),
    mimeType: z.enum([
      "image/png",
      "audio/wav",
      "video/mp4",
      "application/json",
    ]),
    name: z.string().min(1),
    sizeBytes: z.int().positive().optional(),
    uri: z
      .string()
      .regex(
        /^opencut:\/\/jobs\/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\/artifact$/u
      ),
  })
  .strict();

export const jobSchema = z
  .object({
    artifact: artifactSchema.optional(),
    artifactResource: artifactResourceSchema.optional(),
    audioAnalysis: audioAnalysisSummarySchema.optional(),
    createdAtMs: milliseconds,
    error: publicErrorSchema.optional(),
    expiresAtMs: milliseconds.nullable(),
    generatedArtifact: z
      .object({ expiresAtMs: milliseconds, token: id })
      .strict()
      .optional(),
    jobId: id,
    kind: z.enum([
      "preview",
      "preview_range",
      "export",
      "tts",
      "speech_preview",
      "speech_regenerate",
      "transcription_preview",
      "audio_analysis",
    ]),
    persistence: z.literal("process"),
    progress: finite.min(0).max(1),
    projectId: id,
    result: z.union([ttsResultSchema, speechRegenerateResultSchema]).optional(),
    revision: z.int().nonnegative(),
    speechPreview: speechPreviewResultSchema.optional(),
    status: z.enum(["queued", "running", "completed", "failed", "cancelled"]),
    transcriptionPreview: transcriptionPreviewResultSchema.optional(),
    updatedAtMs: milliseconds,
  })
  .strict();

export const headlessEditSchema = z.discriminatedUnion("operation", [
  z.strictObject({
    normalization: masterNormalizationSchema,
    operation: z.literal("audio_master_set_normalization"),
  }),
  z.strictObject({
    busId: id,
    ducking: audioBusDuckingSchema,
    operation: z.literal("audio_bus_set_ducking"),
  }),
  z.strictObject({
    busId: id,
    dsp: audioBusDspSchema,
    operation: z.literal("audio_bus_set_dsp"),
  }),
  z.strictObject({
    ...audioEventInputFields,
    operation: z.literal("timeline_add_audio_event"),
    resultAlias: z
      .string()
      .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
      .optional(),
  }),
  z.strictObject({
    ...soundEventInputFields,
    operation: z.literal("sound_event_register"),
    resultAlias: z
      .string()
      .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
      .optional(),
  }),
  z.strictObject({
    busId: id,
    operation: z.literal("audio_bus_set_route"),
    outputBusId: id,
  }),
  z.strictObject({
    busId: id.nullable(),
    operation: z.literal("audio_track_route"),
    scope: audioBusScope,
    trackId: id,
  }),
  z.strictObject({
    alignment: speechAlignmentSchema.optional(),
    assetId: id,
    markerPolicy: speechMarkerPolicySchema,
    operation: z.literal("speech_markers_generate"),
    resultAlias: z
      .string()
      .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
      .optional(),
    scope: markerScope,
    startMs: safeMilliseconds,
  }),
  z.strictObject({
    kind: z.literal("cue"),
    name: markerIdentifier,
    operation: z.literal("marker_create"),
    resultAlias: z
      .string()
      .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
      .optional(),
    scope: markerScope,
    timeMs: safeMilliseconds,
  }),
  z.strictObject({
    kind: z.literal("cue"),
    markerId: id,
    name: markerIdentifier,
    operation: z.literal("marker_update"),
    scope: markerScope,
    timeMs: safeMilliseconds,
  }),
  z.strictObject({
    markerId: id,
    operation: z.literal("marker_delete"),
    scope: markerScope,
  }),
  z.strictObject({
    itemId: id,
    operation: z.literal("set_item_start_time"),
    scope: markerScope,
    time: timeExpressionSchema,
  }),
  addComponentInstanceSchema
    .extend({
      operation: z.literal("add_component_instance"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  componentInstanceUpdateSchema
    .extend({ operation: z.literal("component_instance_update") })
    .strict(),
  componentInstanceDuplicateSchema
    .extend({
      operation: z.literal("component_instance_duplicate"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  z
    .object({
      componentId: id,
      operation: z.literal("component_define_slots"),
      slots: z.array(templateSlotSchema).max(128),
    })
    .strict(),
  componentFieldsSchema
    .extend({
      operation: z.literal("component_create"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  componentFieldsSchema
    .extend({ componentId: id, operation: z.literal("component_update") })
    .strict(),
  z
    .object({ componentId: id, operation: z.literal("component_delete") })
    .strict(),
  z
    .object({
      durationMs: positiveMilliseconds,
      operation: z.literal("add_group"),
      parent: parentReferenceSchema.nullable().optional(),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      staggerMs: z.int().min(0).max(60_000).optional(),
      startMs: milliseconds,
      trackId: id,
      transform2d: transform2dSchema.nullable().optional(),
    })
    .strict(),
  z
    .object({
      itemId: id,
      operation: z.literal("item_set_parent"),
      parent: parentReferenceSchema.nullable(),
    })
    .strict(),
  z
    .object({
      groupId: id,
      operation: z.literal("group_ungroup"),
    })
    .strict(),
  z
    .object({
      assetId: id,
      durationMs: positiveMilliseconds,
      operation: z.literal("add_media"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      sourceInMs: milliseconds,
      startMs: milliseconds,
      trackId: id,
    })
    .strict(),
  z
    .object({
      color: z.string().regex(/^#[0-9a-fA-F]{6}$/),
      document: richTextDocumentSchema.optional(),
      durationMs: positiveMilliseconds,
      fontFamily: z.string().min(1).max(200).optional(),
      fontPath: z.string().min(1).max(1000).optional(),
      fontSize: z.int().min(1).max(1000),
      operation: z.literal("add_text"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      startMs: milliseconds,
      style: textStyleSchema.default(DEFAULT_TEXT_STYLE),
      text: z.string().min(1).max(4096).optional(),
      trackId: id,
      transform: transformSchema,
    })
    .strict(),
  z
    .object({
      color,
      durationMs: positiveMilliseconds,
      operation: z.literal("add_solid_color"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      startMs: milliseconds,
      trackId: id,
      transform: transformSchema,
    })
    .strict(),
  addSvgSchema
    .extend({
      operation: z.literal("add_svg"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  addGridSchema
    .extend({
      operation: z.literal("add_grid"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  addRepeaterSchema
    .extend({
      operation: z.literal("add_repeater"),
      repeater: repeaterEditDescriptorSchema,
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  addShapeSchema
    .extend({
      operation: z.literal("add_shape"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
    })
    .strict(),
  z
    .object({
      color,
      durationMs: positiveMilliseconds,
      height: z.int().positive().max(4320),
      operation: z.literal("add_rectangle"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      startMs: milliseconds,
      trackId: id,
      transform: transformSchema,
      width: z.int().positive().max(7680),
    })
    .strict(),
  z
    .object({
      blendMode: blendModeSchema.optional(),
      clip: compositionClipSchema.nullable().optional(),
      color: color.optional(),
      crop: mediaCropSchema.optional(),
      document: richTextDocumentSchema.optional(),
      effects: z.array(visualEffectSchema).max(16).optional(),
      fill: paintSchema.nullable().optional(),
      fontFamily: z.string().min(1).max(200).nullable().optional(),
      fontPath: z.string().min(1).max(1000).nullable().optional(),
      fontSize: z.int().min(1).max(1000).optional(),
      geometry: shapeGeometrySchema.optional(),
      grid: gridDescriptorSchema.optional(),
      height: z.int().positive().max(4320).optional(),
      itemId: id,
      masks: maskStackSchema.optional(),
      matte: matteReferenceSchema.nullable().optional(),
      matteOnly: z.boolean().optional(),
      motionBlur: motionBlurSchema.optional(),
      operation: z.literal("update_item"),
      repeater: repeaterEditDescriptorSchema.optional(),
      staggerMs: z.int().min(0).max(60_000).optional(),
      stroke: strokeSchema.nullable().optional(),
      style: textStyleSchema.optional(),
      text: z.string().min(1).max(4096).optional(),
      transform: transformSchema.optional(),
      transform2d: transform2dSchema.nullable().optional(),
      width: z.int().positive().max(7680).optional(),
    })
    .strict(),
  z
    .object({
      itemId: id,
      operation: z.literal("move_item"),
      startMs: milliseconds,
      trackId: id,
    })
    .strict(),
  z
    .object({
      durationMs: positiveMilliseconds,
      itemId: id,
      operation: z.literal("trim_item"),
      sourceInMs: milliseconds.optional(),
      startMs: milliseconds,
    })
    .strict(),
  z.object({ itemId: id, operation: z.literal("delete_item") }).strict(),
  z
    .object({
      itemId: id,
      keyframes: z.array(keyframeSchema).max(1000),
      operation: z.literal("set_keyframes"),
    })
    .strict(),
  z
    .object({
      ...animationPresetEditFields,
      operation: z.literal("apply_animation_preset"),
    })
    .strict(),
  z
    .object({
      animationChannels: z.array(animationChannelSchema).max(64),
      itemId: id,
      operation: z.literal("set_animation_channels"),
    })
    .strict(),
  z
    .object({
      durationMs: positiveMilliseconds,
      fromItemId: id,
      operation: z.literal("add_transition"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      startMs: milliseconds,
      toItemId: id.optional(),
      trackId: id,
      transitionType: z.enum(["fade", "crossfade"]),
    })
    .strict(),
  z
    .object({
      audio: audioSchema,
      itemId: id,
      operation: z.literal("set_audio"),
    })
    .strict(),
  z
    .object({
      itemId: id,
      operation: z.literal("split_item"),
      splitMs: milliseconds,
    })
    .strict(),
  z
    .object({
      itemIds: z.array(id).min(1).max(100),
      offsetMs: milliseconds,
      operation: z.literal("duplicate_items"),
    })
    .strict(),
  z
    .object({
      audioRole: audioRoleSchema.default("unassigned"),
      ducking: duckingSchema.optional(),
      index: z.int().nonnegative().optional(),
      name: z.string().trim().min(1).max(128),
      operation: z.literal("create_track"),
      resultAlias: z
        .string()
        .regex(/^[A-Za-z][A-Za-z0-9_-]{0,63}$/)
        .optional(),
      trackType: z.enum(["video", "overlay", "audio", "caption"]),
    })
    .strict(),
  z
    .object({
      audioRole: audioRoleSchema.optional(),
      ducking: duckingSchema.nullable().optional(),
      hidden: z.boolean().optional(),
      index: z.int().nonnegative().optional(),
      locked: z.boolean().optional(),
      muted: z.boolean().optional(),
      name: z.string().trim().min(1).max(128).optional(),
      operation: z.literal("update_track"),
      trackId: id,
    })
    .strict(),
  z
    .object({
      itemId: id,
      operation: z.literal("item_set_z_index"),
      zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
    })
    .strict(),
  z
    .object({
      index: z.int().nonnegative(),
      itemId: id,
      operation: z.literal("item_reorder"),
    })
    .strict(),
  z
    .object({
      index: z.int().nonnegative(),
      operation: z.literal("track_reorder"),
      trackId: id,
    })
    .strict(),
  z.object({ operation: z.literal("delete_track"), trackId: id }).strict(),
  z
    .object({
      hidden: z.boolean(),
      itemId: id,
      operation: z.literal("set_item_visibility"),
    })
    .strict(),
]);

export const editDraftSchema = z
  .object({
    audioEventAssetIds: z.array(id).min(1).max(100).optional(),
    baseRevision: z.int().nonnegative(),
    createdAtMs: milliseconds,
    fontCatalog: fontCatalogSchema,
    fontSteps: fontStepsSchema,
    id,
    label: z.string().nullable(),
    operations: z.array(headlessEditSchema).min(1).max(100),
    projectId: id,
    updatedAtMs: milliseconds,
    version: z.literal(2),
  })
  .strict();

export const schemas = {
  addComponentInstance: projectRevisionSchema
    .extend(addComponentInstanceSchema.shape)
    .strict(),
  addGroup: projectRevisionSchema
    .extend({
      durationMs: positiveMilliseconds,
      parent: parentReferenceSchema.nullable().optional(),
      staggerMs: z.int().min(0).max(60_000).optional(),
      startMs: milliseconds,
      trackId: id,
      transform2d: transform2dSchema.nullable().optional(),
    })
    .strict(),
  assetDelete: projectRevisionSchema.extend({ assetId: id }).strict(),
  assetImport: projectRevisionSchema
    .extend({
      mediaType: z.enum(["image", "video", "audio"]),
      path: z.string().min(1),
    })
    .strict(),
  audioAnalyzeMix: projectRevisionSchema
    .extend({
      endMs: z.int().min(1).max(600_000),
      startMs: z.int().min(0).max(600_000),
      waveformBins: z.int().min(1).max(4096),
    })
    .strict(),
  audioBusSetDsp: projectRevisionSchema
    .extend({ busId: id, dsp: audioBusDspSchema })
    .strict(),
  audioBusSetDucking: projectRevisionSchema
    .extend({ busId: id, ducking: audioBusDuckingSchema })
    .strict(),
  audioBusSetRoute: projectRevisionSchema
    .extend({ busId: id, outputBusId: id })
    .strict(),
  audioMasterSetNormalization: projectRevisionSchema
    .extend({ normalization: masterNormalizationSchema })
    .strict(),
  audioTrackRoute: projectRevisionSchema
    .extend({ busId: id.nullable(), scope: audioBusScope, trackId: id })
    .strict(),
  componentCreate: projectRevisionSchema
    .extend(componentFieldsSchema.shape)
    .strict(),
  componentDefineSlots: projectRevisionSchema
    .extend({ componentId: id, slots: z.array(templateSlotSchema).max(128) })
    .strict(),
  componentDelete: projectRevisionSchema.extend({ componentId: id }).strict(),
  componentInstanceDuplicate: projectRevisionSchema
    .extend(componentInstanceDuplicateSchema.shape)
    .strict(),
  componentInstanceUpdate: projectRevisionSchema
    .extend(componentInstanceUpdateSchema.shape)
    .strict(),
  componentUpdate: projectRevisionSchema
    .extend(componentFieldsSchema.shape)
    .extend({ componentId: id })
    .strict(),
  draftCommit: projectRevisionSchema.extend({ draftId: id }).strict(),
  draftCreate: projectRevisionSchema
    .extend({
      label: z.string().trim().min(1).max(200).optional(),
      operations: z.array(headlessEditSchema).min(1).max(100),
    })
    .strict(),
  draftDiscard: z.object({ draftId: id, projectId: id }).strict(),
  draftGet: z.object({ draftId: id, projectId: id }).strict(),
  draftPreviewFrame: z
    .object({ draftId: id, projectId: id, timeMs: milliseconds })
    .strict(),
  draftRebase: projectRevisionSchema.extend({ draftId: id }).strict(),
  draftUpdate: projectRevisionSchema
    .extend({
      draftId: id,
      label: z.string().trim().min(1).max(200).optional(),
      operations: z.array(headlessEditSchema).min(1).max(100),
    })
    .strict(),
  editorGetStatus: z
    .object({
      protocolVersion: z.literal(1).optional(),
      styledTextLayersVersion: z.literal(1).optional(),
      textLayoutVersion: z.literal(2).optional(),
    })
    .strict(),
  groupUngroup: projectRevisionSchema.extend({ groupId: id }).strict(),
  itemReorder: projectRevisionSchema
    .extend({ index: z.int().nonnegative(), itemId: id })
    .strict(),
  itemSetParent: projectRevisionSchema
    .extend({ itemId: id, parent: parentReferenceSchema.nullable() })
    .strict(),
  itemSetZIndex: projectRevisionSchema
    .extend({
      itemId: id,
      zIndex: z.int().min(-2_147_483_648).max(2_147_483_647),
    })
    .strict(),
  jobCancel: z.object({ jobId: id }).strict(),
  jobGetStatus: z
    .object({ includeBinary: z.boolean().optional(), jobId: id })
    .strict(),
  markerCreate: projectRevisionSchema
    .extend({
      kind: z.literal("cue"),
      name: markerIdentifier,
      scope: markerScope,
      timeMs: safeMilliseconds,
    })
    .strict(),
  markerDelete: projectRevisionSchema
    .extend({
      markerId: id,
      scope: markerScope,
    })
    .strict(),
  markerUpdate: projectRevisionSchema
    .extend({
      kind: z.literal("cue"),
      markerId: id,
      name: markerIdentifier,
      scope: markerScope,
      timeMs: safeMilliseconds,
    })
    .strict(),
  narrationProfileApply: z
    .object({ application: narrationProfileApplicationSchema })
    .strict(),
  narrationProfileCreate: z
    .object({ settings: narrationProfileSettingsSchema })
    .strict(),
  narrationProfileGet: z.object({ profileId: z.string() }).strict(),
  narrationProfileList: z.object({}).strict(),
  narrationProfileUpdate: z
    .object({
      expectedVersion: z.int().positive(),
      profileId: z.string(),
      settings: narrationProfileSettingsSchema,
    })
    .strict(),
  previewRenderFrame: projectRevisionSchema
    .extend({ timeMs: milliseconds })
    .strict(),
  previewRenderRange: projectRevisionSchema
    .extend({
      endMs: positiveMilliseconds,
      fps: z.int().min(1).max(120),
      includeAudio: z.boolean().default(false),
      resolution: z
        .object({
          height: z.int().positive().max(4320),
          width: z.int().positive().max(7680),
        })
        .strict(),
      startMs: milliseconds,
    })
    .refine(
      (value) => value.startMs < value.endMs,
      "startMs must be less than endMs"
    ),
  previewReviewRange: projectRevisionSchema
    .extend({
      endMs: positiveMilliseconds,
      fps: z.int().min(1).max(120).optional(),
      includeAudio: z.boolean().default(true),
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
        .default("project"),
      startMs: milliseconds,
    })
    .strict()
    .refine(
      (value) => value.startMs < value.endMs,
      "startMs must be less than endMs"
    ),
  projectCreate: z
    .object({
      fps: z.int().min(1).max(120).default(30),
      height: z.int().positive().max(4320).default(1080),
      name: z.string().trim().min(1).max(200),
      width: z.int().positive().max(7680).default(1920),
    })
    .strict(),
  projectExportVideo: projectRevisionSchema
    .extend({
      format: z.literal("mp4"),
      overwrite: z.boolean().default(false),
      relativePath: z
        .string()
        .min(1)
        .regex(/\.mp4$/i),
      resolution: z.enum(["project", "1080p", "720p"]),
    })
    .strict(),
  projectGetState: z
    .object({ projectId: id, timeRange: timeRangeSchema.optional() })
    .strict(),
  projectOpen: z.object({ projectId: id }).strict(),
  projectRedo: projectRevisionSchema,
  projectUndo: projectRevisionSchema,
  setItemStartTime: projectRevisionSchema
    .extend({
      itemId: id,
      scope: markerScope,
      time: timeExpressionSchema,
    })
    .strict(),
  soundEventRegister: projectRevisionSchema
    .extend(soundEventInputFields)
    .strict(),
  speechCommitPreview: projectRevisionSchema
    .extend({
      placement: z.discriminatedUnion("type", [
        z
          .object({
            markerPolicy: speechMarkerPolicySchema.optional(),
            startMs: milliseconds,
            trackId: id,
            type: z.literal("insert"),
          })
          .strict(),
        z.object({ itemId: id, type: z.literal("replace") }).strict(),
      ]),
      token: id,
    })
    .strict(),
  speechDiscardPreview: z.object({ token: id }).strict(),
  speechEstimate: z.object({ source: speechSourceSchema }).strict(),
  speechGenerateAndInsert: projectRevisionSchema
    .extend({
      language: z.string().min(1).optional(),
      markerPolicy: speechMarkerPolicySchema.optional(),
      profile: narrationProfileSelectionSchema.optional(),
      speed: finite.positive().optional(),
      startMs: milliseconds,
      text: z.string().trim().min(1).max(5000),
      textOptions: speechTextOptionsSchema.optional(),
      trackId: id,
      voice: speechVoiceIdSchema.optional(),
    })
    .strict(),
  speechListVoices: z
    .object({ language: z.string().min(1).optional() })
    .strict(),
  speechMarkersGenerate: projectRevisionSchema
    .extend({
      alignment: speechAlignmentSchema.optional(),
      assetId: id,
      markerPolicy: speechMarkerPolicySchema,
      scope: markerScope,
      startMs: safeMilliseconds,
    })
    .strict(),
  speechPreview: z.object({ source: speechSourceSchema }).strict(),
  speechRegenerate: projectRevisionSchema
    .extend({
      itemId: id,
      language: z.string().min(1).optional(),
      profile: narrationProfileSelectionSchema.optional(),
      speed: finite.positive().optional(),
      text: z.string().trim().min(1).max(5000).optional(),
      textOptions: speechTextOptionsSchema.optional(),
      voice: speechVoiceIdSchema.optional(),
    })
    .strict(),
  timelineAddAudioEvent: projectRevisionSchema
    .extend(audioEventInputFields)
    .strict(),
  timelineAddGrid: projectRevisionSchema.extend(addGridSchema.shape).strict(),
  timelineAddMedia: projectRevisionSchema
    .extend({
      assetId: id,
      durationMs: positiveMilliseconds,
      sourceInMs: milliseconds.default(0),
      startMs: milliseconds,
      trackId: id,
    })
    .strict(),
  timelineAddRectangle: projectRevisionSchema
    .extend({
      color,
      durationMs: positiveMilliseconds,
      height: z.int().positive().max(4320),
      startMs: milliseconds,
      trackId: id,
      transform: transformSchema.default({
        opacity: 1,
        positionX: 0,
        positionY: 0,
        scale: 1,
      }),
      width: z.int().positive().max(7680),
    })
    .strict(),
  timelineAddRepeater: projectRevisionSchema
    .extend(addRepeaterSchema.shape)
    .strict(),
  timelineAddShape: projectRevisionSchema.extend(addShapeSchema.shape).strict(),
  timelineAddSolidColor: projectRevisionSchema
    .extend({
      color,
      durationMs: positiveMilliseconds,
      startMs: milliseconds,
      trackId: id,
      transform: transformSchema.default({
        opacity: 1,
        positionX: 0,
        positionY: 0,
        scale: 1,
      }),
    })
    .strict(),
  timelineAddSvg: projectRevisionSchema.extend(addSvgSchema.shape).strict(),
  timelineAddText: projectRevisionSchema
    .extend({
      color: z
        .string()
        .regex(/^#[0-9a-fA-F]{6}$/)
        .default("#ffffff"),
      document: richTextDocumentSchema.optional(),
      durationMs: positiveMilliseconds,
      fontFamily: z.string().min(1).max(200).optional(),
      fontPath: z.string().min(1).max(1000).optional(),
      fontSize: z.int().min(1).max(1000).default(64),
      startMs: milliseconds,
      style: textStyleSchema.default(DEFAULT_TEXT_STYLE),
      text: z.string().min(1).max(4096).optional(),
      trackId: id,
      transform: transformSchema.default({
        opacity: 1,
        positionX: 0,
        positionY: 0,
        scale: 1,
      }),
    })
    .strict(),
  timelineAddTransition: projectRevisionSchema
    .extend({
      durationMs: positiveMilliseconds,
      fromItemId: id,
      startMs: milliseconds,
      toItemId: id.optional(),
      trackId: id,
      transitionType: z.enum(["fade", "crossfade"]),
    })
    .strict(),
  timelineApplyAnimationPreset: projectRevisionSchema
    .extend(animationPresetEditFields)
    .strict(),
  timelineBatchEdit: projectRevisionSchema
    .extend({ operations: z.array(headlessEditSchema).min(1).max(100) })
    .strict(),
  timelineDeleteItem: projectRevisionSchema.extend({ itemId: id }).strict(),
  timelineDuplicateItems: projectRevisionSchema
    .extend({
      itemIds: z.array(id).min(1).max(100),
      offsetMs: milliseconds,
    })
    .strict(),
  timelineGetItems: z
    .object({
      itemType: z
        .enum([
          "media",
          "text",
          "solid_color",
          "rectangle",
          "shape",
          "svg",
          "grid",
          "caption",
          "transition",
        ])
        .optional(),
      projectId: id,
      timeRange: timeRangeSchema.optional(),
      trackId: id.optional(),
    })
    .strict(),
  timelineMoveItem: projectRevisionSchema
    .extend({ itemId: id, startMs: milliseconds, trackId: id })
    .strict(),
  timelineSetAnimationChannels: projectRevisionSchema
    .extend({
      animationChannels: z.array(animationChannelSchema).max(64),
      itemId: id,
    })
    .strict(),
  timelineSetAudio: projectRevisionSchema
    .extend({ audio: audioSchema, itemId: id })
    .strict(),
  timelineSetItemVisibility: projectRevisionSchema
    .extend({ hidden: z.boolean(), itemId: id })
    .strict(),
  timelineSetKeyframes: projectRevisionSchema
    .extend({ itemId: id, keyframes: z.array(keyframeSchema).max(1000) })
    .strict(),
  timelineSplitItem: projectRevisionSchema
    .extend({ itemId: id, splitMs: milliseconds })
    .strict(),
  timelineTrimItem: projectRevisionSchema
    .extend({
      durationMs: positiveMilliseconds,
      itemId: id,
      sourceInMs: milliseconds.optional(),
      startMs: milliseconds,
    })
    .strict(),
  timelineUpdateItem: projectRevisionSchema
    .extend({
      blendMode: blendModeSchema.optional(),
      clip: compositionClipSchema.nullable().optional(),
      color: color.optional(),
      crop: mediaCropSchema.optional(),
      document: richTextDocumentSchema.optional(),
      effects: z.array(visualEffectSchema).max(16).optional(),
      fill: paintSchema.nullable().optional(),
      fontFamily: z.string().min(1).max(200).nullable().optional(),
      fontPath: z.string().min(1).max(1000).nullable().optional(),
      fontSize: z.int().min(1).max(1000).optional(),
      geometry: shapeGeometrySchema.optional(),
      grid: gridDescriptorSchema.optional(),
      height: z.int().positive().max(4320).optional(),
      itemId: id,
      masks: maskStackSchema.optional(),
      matte: matteReferenceSchema.nullable().optional(),
      matteOnly: z.boolean().optional(),
      motionBlur: motionBlurSchema.optional(),
      repeater: repeaterDescriptorSchema.optional(),
      staggerMs: z.int().min(0).max(60_000).optional(),
      stroke: strokeSchema.nullable().optional(),
      style: textStyleSchema.optional(),
      text: z.string().min(1).max(4096).optional(),
      transform: transformSchema.optional(),
      transform2d: transform2dSchema.nullable().optional(),
      width: z.int().positive().max(7680).optional(),
    })
    .strict()
    .refine(
      (value) =>
        Object.entries(value).some(
          ([key, entry]) =>
            !["projectId", "expectedRevision", "itemId"].includes(key) &&
            entry !== undefined
        ),
      "provide an item update"
    ),
  trackCreate: projectRevisionSchema
    .extend({
      audioRole: audioRoleSchema.default("unassigned"),
      ducking: duckingSchema.optional(),
      index: z.int().nonnegative().optional(),
      name: z.string().trim().min(1).max(128),
      trackType: z.enum(["video", "overlay", "audio", "caption"]),
    })
    .strict(),
  trackDelete: projectRevisionSchema.extend({ trackId: id }).strict(),
  trackReorder: projectRevisionSchema
    .extend({ index: z.int().nonnegative(), trackId: id })
    .strict(),
  trackUpdate: projectRevisionSchema
    .extend({
      audioRole: audioRoleSchema.optional(),
      ducking: duckingSchema.nullable().optional(),
      hidden: z.boolean().optional(),
      index: z.int().nonnegative().optional(),
      locked: z.boolean().optional(),
      muted: z.boolean().optional(),
      name: z.string().trim().min(1).max(128).optional(),
      trackId: id,
    })
    .strict()
    .refine(
      (value) =>
        value.hidden !== undefined ||
        value.audioRole !== undefined ||
        value.ducking !== undefined ||
        value.index !== undefined ||
        value.locked !== undefined ||
        value.muted !== undefined ||
        value.name !== undefined,
      "provide at least one track update"
    ),
  transcriptionCommitPreview: projectRevisionSchema
    .extend({
      captionTrackId: id.optional(),
      style: z
        .object({
          backgroundColor: z.string().regex(/^#[0-9a-fA-F]{6}$/),
          bottomMarginPx: z.int().nonnegative().max(4320),
          color: z.string().regex(/^#[0-9a-fA-F]{6}$/),
          fontSize: z.int().min(1).max(1000),
        })
        .strict()
        .optional(),
      token: id,
    })
    .strict(),
  transcriptionDiscardPreview: z.object({ token: id }).strict(),
  transcriptionEstimate: z
    .object({
      assetId: id,
      knownText: z.string().optional(),
      language: z.string().min(1).optional(),
      projectId: id,
    })
    .strict(),
  transcriptionGetStatus: z.object({}).strict(),
  transcriptionPreview: z
    .object({
      assetId: id,
      knownText: z.string().optional(),
      language: z.string().min(1).optional(),
      projectId: id,
    })
    .strict(),
  ttsCommitGeneratedArtifact: z
    .object({ artifactToken: id, expectedRevision: z.int().nonnegative() })
    .strict(),
  ttsGenerateAndInsert: projectRevisionSchema
    .extend({
      language: z.string().min(1).optional(),
      markerPolicy: speechMarkerPolicySchema.optional(),
      profile: narrationProfileSelectionSchema.optional(),
      speed: finite.positive().optional(),
      startMs: milliseconds,
      text: z.string().trim().min(1),
      textOptions: speechTextOptionsSchema.optional(),
      trackId: id,
      voice: speechVoiceIdSchema.optional(),
    })
    .strict(),
  ttsGetStatus: z.object({}).strict(),
} as const;

export type Job = z.infer<typeof jobSchema>;
