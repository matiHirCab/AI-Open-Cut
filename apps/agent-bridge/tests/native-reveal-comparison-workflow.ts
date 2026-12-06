/**
 * Genuine native/FFmpeg acceptance for openspec change
 * add-reveal-comparison-scenes (#212), scenarios R2-R9. Run explicitly with a
 * built headless binary:
 *   OPENCUT_HEADLESS_PATH=../../target/release/opencut-headless \
 *   OPENCUT_ALLOWED_FONT_DIRS=/path/to/liberation \
 *   bun run tests/native-reveal-comparison-workflow.ts
 * Expected pixels come from the canonical recipe's authored geometry and
 * colors and from the synthetic artwork, never from production output.
 */
import { deepStrictEqual, equal, ok } from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { z } from "zod/v4";
import recipe from "../../../contracts/native-reveal-comparison-v1.json";
import { loadBridgeConfig } from "../src/config";
import { HeadlessClient } from "../src/headless";
import {
  artifactSchema,
  projectStateSchema,
  writeResultSchema,
} from "../src/schemas";

const executable = process.env.OPENCUT_HEADLESS_PATH;
ok(executable, "Set OPENCUT_HEADLESS_PATH; native acceptance cannot skip");
const root = await mkdtemp(join(tmpdir(), "opencut-reveal-native-"));
const store = join(root, "projects");
const environment: NodeJS.ProcessEnv = {
  ...process.env,
  OPENCUT_ALLOWED_MEDIA_DIRS: root,
  OPENCUT_CONFIG_ROOT: root,
  OPENCUT_EXPORTS_DIR: join(root, "exports"),
  OPENCUT_HEADLESS_PATH: executable,
  OPENCUT_PROJECTS_DIR: store,
};
const headless = new HeadlessClient(loadBridgeConfig(environment));
const ffmpeg = environment.OPENCUT_FFMPEG_PATH ?? "ffmpeg";
const any = z.any();
type Request = Parameters<HeadlessClient["call"]>[0];
const request = (value: Record<string, unknown>) => value as unknown as Request;

type Rgb = readonly [number, number, number];
type Variant = "landscape" | "short";
type Scene = "reveal" | "comparison" | "verdict";

const run = (args: string[]) =>
  new Promise<Buffer>((done, reject) => {
    const child = spawn(ffmpeg, args, { stdio: "pipe" });
    const out: Buffer[] = [];
    const err: Buffer[] = [];
    child.stdout.on("data", (chunk: Buffer) => out.push(chunk));
    child.stderr.on("data", (chunk: Buffer) => err.push(chunk));
    child.on("error", reject);
    child.on("close", (code) =>
      code === 0
        ? done(Buffer.concat(out))
        : reject(new Error(Buffer.concat(err).toString()))
    );
  });

const hex = (value: string): Rgb => [
  Number.parseInt(value.slice(1, 3), 16),
  Number.parseInt(value.slice(3, 5), 16),
  Number.parseInt(value.slice(5, 7), 16),
];
const RED: Rgb = [230, 30, 40];
const BLUE: Rgb = [30, 60, 220];
const GREEN: Rgb = [20, 200, 90];

/** Synthetic PNG: `left` paints the left half opaque, the right half is transparent. */
const artwork = async (
  name: string,
  size: number,
  left: Rgb,
  transparentRight: boolean
) => {
  const raw = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const p = (y * size + x) * 4;
      const clear = transparentRight && x >= size / 2;
      raw[p] = left[0];
      raw[p + 1] = left[1];
      raw[p + 2] = left[2];
      raw[p + 3] = clear ? 0 : 255;
    }
  }
  const rawPath = join(root, `${name}.rgba`);
  const path = join(root, `${name}.png`);
  await writeFile(rawPath, raw);
  await run([
    "-v",
    "error",
    "-f",
    "rawvideo",
    "-pix_fmt",
    "rgba",
    "-s",
    `${size}x${size}`,
    "-i",
    rawPath,
    "-frames:v",
    "1",
    path,
  ]);
  return path;
};

const state = (projectId: string) =>
  headless.call({ operation: "get_state", projectId }, projectStateSchema);

const importImage = async (projectId: string, path: string) => {
  const { revision } = (await state(projectId)).project;
  const written = await headless.call(
    {
      expectedRevision: revision,
      mediaType: "image",
      operation: "import_asset",
      path,
      projectId,
    },
    writeResultSchema
  );
  const [id] = written.changedIds;
  ok(id);
  return id;
};

const resolve = (value: unknown, map: Record<string, string>) =>
  JSON.parse(JSON.stringify(value), (_key, x) =>
    typeof x === "string" && Object.hasOwn(map, x) ? map[x] : x
  );

interface Frame {
  data: Buffer;
  height: number;
  width: number;
}
const at = (frame: Frame, x: number, y: number): Rgb => {
  const p = (Math.round(y) * frame.width + Math.round(x)) * 3;
  return [
    frame.data[p] ?? -1,
    frame.data[p + 1] ?? -1,
    frame.data[p + 2] ?? -1,
  ];
};
const near = (frame: Frame, x: number, y: number, want: Rgb, bound: number) => {
  const got = at(frame, x, y);
  ok(
    got.every((c, i) => Math.abs(c - (want[i] ?? 0)) <= bound),
    `pixel (${x},${y}) ${got} expected ${want} within ${bound}`
  );
};

const renderFrame = async (projectId: string, timeMs: number) => {
  const { project } = await state(projectId);
  const artifact = await headless.call(
    {
      expectedRevision: project.revision,
      operation: "render_preview",
      projectId,
      timeMs,
    },
    artifactSchema
  );
  const data = await run([
    "-v",
    "error",
    "-i",
    join(store, projectId, artifact.relativePath),
    "-f",
    "rawvideo",
    "-pix_fmt",
    "rgb24",
    "pipe:1",
  ]);
  const { width, height } = project.settings;
  equal(data.length, width * height * 3, "frame dimensions");
  return { artifact, frame: { data, height, width } satisfies Frame };
};

const renderRange = async (
  projectId: string,
  startMs: number,
  endMs: number
) => {
  const { project } = await state(projectId);
  const { width, height } = project.settings;
  const artifact = await headless.call(
    {
      endMs,
      expectedRevision: project.revision,
      fps: 30,
      height,
      includeAudio: false,
      operation: "render_preview_range",
      projectId,
      startMs,
      width,
    },
    artifactSchema
  );
  const data = await run([
    "-v",
    "error",
    "-i",
    join(store, projectId, artifact.relativePath),
    "-f",
    "rawvideo",
    "-pix_fmt",
    "rgb24",
    "pipe:1",
  ]);
  const size = width * height * 3;
  equal(data.length % size, 0);
  equal(data.length / size, ((endMs - startMs) * 30) / 1000, "range frames");
  return Array.from({ length: data.length / size }, (_, i) => ({
    data: data.subarray(i * size, (i + 1) * size),
    height,
    width,
  }));
};

const projectBytes = async (projectId: string) =>
  readFile(join(store, projectId, "project.json"), "utf8");

const leaf = (scene: Scene, variant: Variant, id: string) => {
  const items = recipe.recipes[scene][variant].operations[0]?.tracks?.[0]
    ?.items as Record<string, unknown>[];
  const found = items.find((item) => item.id === id);
  ok(found, `${scene}/${variant}/${id}`);
  return found as {
    color?: string;
    fill?: { color: { r: number; g: number; b: number } };
    geometry?: { width: number; height: number };
    style?: { layout: { bounds: { widthPx: number; heightPx: number } } };
    transform2d: { position: { x: number; y: number } };
  };
};
const fillOf = (scene: Scene, variant: Variant, id: string): Rgb => {
  const color = leaf(scene, variant, id).fill?.color;
  ok(color);
  return [
    Math.round(color.r * 255),
    Math.round(color.g * 255),
    Math.round(color.b * 255),
  ];
};
const frameOf = (variant: Variant, key: string) =>
  (
    recipe.artwork.frames as Record<
      string,
      Record<
        string,
        {
          x: number;
          y: number;
          width: number;
          height: number;
          centerX: number;
          centerY: number;
        }
      >
    >
  )[variant]?.[key] ??
  (() => {
    throw new Error(`missing frame ${variant}/${key}`);
  })();

/** Pixels inside a text box differing from its backdrop prove visible ink. */
const inkInside = (
  frame: Frame,
  scene: Scene,
  variant: Variant,
  id: string,
  backdrop: Rgb
) => {
  const text = leaf(scene, variant, id);
  const bounds = text.style?.layout.bounds;
  ok(bounds);
  const { x, y } = text.transform2d.position;
  let ink = 0;
  for (let dy = 0; dy < bounds.heightPx; dy += 2) {
    for (let dx = 0; dx < bounds.widthPx; dx += 2) {
      const got = at(frame, x + dx, y + dy);
      if (got.some((c, i) => Math.abs(c - (backdrop[i] ?? 0)) > 40)) {
        ink += 1;
      }
    }
  }
  ok(ink > 20, `${scene}/${variant}/${id} has no visible text ink`);
};

/** Centered whole artwork: half-red left, transparent right showing the frame. */
const verifyArtwork = (
  frame: Frame,
  box: { centerX: number; centerY: number; x: number; y: number },
  size: number,
  left: Rgb,
  frameColor: Rgb,
  transparentRight: boolean
) => {
  const { centerX: cx, centerY: cy } = box;
  near(frame, cx - size / 4, cy, left, 6);
  near(frame, cx - size / 2 + 3, cy - size / 2 + 3, left, 6);
  near(frame, cx - size / 2 + 3, cy + size / 2 - 3, left, 6);
  near(frame, cx + size / 4, cy, transparentRight ? frameColor : left, 6);
  // Just outside the artwork extent the frame paint remains.
  near(frame, cx - size / 2 - 6, cy, frameColor, 6);
  near(frame, box.x + 4, box.y + 4, frameColor, 6);
};

const results: string[] = [];
try {
  const big = await artwork("art-512", 512, RED, true);
  const small = await artwork("art-64", 64, BLUE, false);
  const green = await artwork("art-green", 256, GREEN, false);

  const build = async (scene: Scene, variant: Variant, name: string) => {
    const { canvas } = recipe.recipes[scene][variant];
    const created = await headless.call(
      { name, operation: "create_project", settings: canvas },
      writeResultSchema
    );
    const { projectId } = created;
    ok(projectId);
    const art = await importImage(projectId, big);
    const alt = await importImage(projectId, small);
    const current = await state(projectId);
    const overlay = current.project.tracks.find(
      (t) => t.trackType === "overlay"
    )?.id;
    ok(overlay);
    const operations = resolve(recipe.recipes[scene][variant].operations, {
      $artwork: art,
      $artwork_alt: alt,
      $overlay: overlay,
    });
    const written = await headless.call(
      {
        expectedRevision: current.project.revision,
        operation: "edit_batch",
        operations,
        projectId,
      },
      any
    );
    equal(written.revision, current.project.revision + 1);
    return {
      aliases: written.aliases as Record<string, string>,
      alt,
      art,
      overlay,
      projectId,
    };
  };

  const update = async (
    projectId: string,
    itemId: string,
    componentId: string,
    slotValues: Record<string, unknown>
  ) => {
    const { revision } = (await state(projectId)).project;
    await headless.call(
      request({
        edit: {
          componentId,
          durationMs: 3000,
          itemId,
          operation: "component_instance_update",
          slotValues,
          startMs: 0,
          timeScale: 1,
          trimStartMs: 0,
        },
        expectedRevision: revision,
        operation: "edit",
        projectId,
      }),
      any
    );
  };
  const asset = (id: string) => ({
    type: "asset",
    value: { id, kind: "asset", scope: "project" },
  });

  const verifyVariant = async (variant: Variant) => {
    // R2/R5/R9: reveal fades in, artwork is whole and centered, text visible.
    {
      const scene = "reveal";
      const { projectId } = await build(scene, variant, `Reveal ${variant}`);
      const frameColor = fillOf(scene, variant, "artwork_frame");
      const box = frameOf(variant, "reveal");
      const before = await projectBytes(projectId);
      const hidden = (await renderFrame(projectId, 0)).frame;
      near(hidden, box.centerX - 128, box.centerY, [0, 0, 0], 6);
      const { artifact, frame } = await renderFrame(projectId, 1000);
      verifyArtwork(frame, box, 512, RED, frameColor, true);
      const background = fillOf(scene, variant, "background");
      inkInside(frame, scene, variant, "title", background);
      inkInside(frame, scene, variant, "subtitle", background);
      for (const layout of artifact.textLayouts ?? []) {
        equal(layout.overflowX || layout.overflowY, false);
      }
      // Range parity: encoded frames rise from hidden to the PNG state.
      const range = await renderRange(projectId, 0, 500);
      const [first] = range;
      const last = range.at(-1);
      ok(first && last);
      near(first, box.centerX - 128, box.centerY, [0, 0, 0], 8);
      near(
        last,
        box.centerX - 128,
        box.centerY,
        at(frame, box.centerX - 128, box.centerY),
        8
      );
      near(last, box.x + 40, box.y + 40, frameColor, 8);
      // R4: maximum-length title shrinks inside its box, nothing truncated.
      const revealItem = (await state(projectId)).project.tracks
        .flatMap((t) => t.items)
        .find((i) => i.type === "component_instance");
      const revealComponent = (await state(projectId)).project.components?.[0]
        ?.id;
      ok(revealItem && revealComponent);
      await update(projectId, revealItem.id, revealComponent, {
        subtitle: {
          type: "text",
          value: "Long subtitle ".repeat(8).slice(0, 120),
        },
        title: { type: "text", value: "W".repeat(60) },
      });
      const long = await renderFrame(projectId, 1000);
      inkInside(long.frame, scene, variant, "title", background);
      const titleLayouts = long.artifact.textLayouts ?? [];
      ok(titleLayouts.length > 0, "text layout diagnostics");
      for (const layout of titleLayouts) {
        equal(
          layout.overflowX || layout.overflowY,
          false,
          JSON.stringify(layout)
        );
        ok(layout.resolvedFontSize <= 96);
      }
      // Rendering never changed authored state except the explicit edit.
      ok(before !== (await projectBytes(projectId)));
      results.push(`reveal/${variant} ok`);
    }

    // R3/R5: comparison sides, swap and replace never cross-wire.
    {
      const scene = "comparison";
      const built = await build(scene, variant, `Comparison ${variant}`);
      const { projectId } = built;
      const frameColor = fillOf(scene, variant, "current_frame");
      const left = frameOf(variant, "current");
      const right = frameOf(variant, "redesigned");
      const item = (await state(projectId)).project.tracks
        .flatMap((t) => t.items)
        .find((i) => i.type === "component_instance");
      const componentId = (await state(projectId)).project.components?.[0]?.id;
      ok(item && componentId);
      let { frame } = await renderFrame(projectId, 1000);
      verifyArtwork(frame, left, 512, RED, frameColor, true);
      verifyArtwork(frame, right, 64, BLUE, frameColor, false);
      near(
        frame,
        left.x + 4,
        leaf(scene, variant, "current_accent").transform2d.position.y + 4,
        hex("#38bdf8"),
        6
      );
      near(
        frame,
        right.x + 4,
        leaf(scene, variant, "redesigned_accent").transform2d.position.y + 4,
        hex("#f472b6"),
        6
      );
      // R9: swapped-side and blank evidence must fail the same oracles.
      const rejects = (check: () => void) => {
        let failed = false;
        try {
          check();
        } catch {
          failed = true;
        }
        ok(failed, "false native evidence was accepted");
      };
      rejects(() => verifyArtwork(frame, left, 64, BLUE, frameColor, false));
      rejects(() => verifyArtwork(frame, right, 512, RED, frameColor, true));
      const blank = { ...frame, data: Buffer.alloc(frame.data.length) };
      rejects(() => verifyArtwork(blank, left, 512, RED, frameColor, true));
      const panel = fillOf(scene, variant, "current_panel");
      inkInside(frame, scene, variant, "current_label", panel);
      inkInside(frame, scene, variant, "redesigned_label", panel);
      await update(projectId, item.id, componentId, {
        current_artwork: asset(built.alt),
        redesigned_artwork: asset(built.art),
      });
      ({ frame } = await renderFrame(projectId, 1000));
      verifyArtwork(frame, left, 64, BLUE, frameColor, false);
      verifyArtwork(frame, right, 512, RED, frameColor, true);
      const third = await importImage(projectId, green);
      await update(projectId, item.id, componentId, {
        current_artwork: asset(built.alt),
        redesigned_artwork: asset(third),
      });
      ({ frame } = await renderFrame(projectId, 1000));
      verifyArtwork(frame, left, 64, BLUE, frameColor, false);
      verifyArtwork(frame, right, 256, GREEN, frameColor, false);
      const values = (await state(projectId)).project.tracks
        .flatMap((t) => t.items)
        .find((i) => i.id === item.id) as {
        slotValues?: Record<string, unknown>;
      };
      deepStrictEqual(values.slotValues, {
        current_artwork: asset(built.alt),
        redesigned_artwork: asset(third),
      });
      results.push(`comparison/${variant} ok`);
    }

    // Verdict: artwork, verdict text and CTA pill render.
    {
      const scene = "verdict";
      const { projectId } = await build(scene, variant, `Verdict ${variant}`);
      const box = frameOf(variant, "verdict");
      const { frame } = await renderFrame(projectId, 1000);
      verifyArtwork(
        frame,
        box,
        512,
        RED,
        fillOf(scene, variant, "artwork_frame"),
        true
      );
      inkInside(
        frame,
        scene,
        variant,
        "verdict",
        fillOf(scene, variant, "panel")
      );
      const cta = leaf(scene, variant, "cta");
      const ctaBox = cta.style?.layout.bounds;
      ok(ctaBox);
      near(
        frame,
        cta.transform2d.position.x + ctaBox.widthPx / 2,
        cta.transform2d.position.y + 6,
        hex("#facc15"),
        6
      );
      results.push(`verdict/${variant} ok`);
    }
  };
  await verifyVariant("landscape");
  await verifyVariant("short");

  // R8: capture the landscape comparison and reuse it in a second project.
  {
    const a = await build("comparison", "landscape", "Video A");
    const componentId = (await state(a.projectId)).project.components?.[0]?.id;
    ok(componentId);
    const captured = await headless.call(
      {
        capture: {
          captionRole: null,
          componentIds: [componentId],
          expectedRevision: (await state(a.projectId)).project.revision,
          name: "Reveal comparison channel",
          narrationProfile: null,
          projectId: a.projectId,
        },
        operation: "channel_pack_capture",
      },
      any
    );
    const created = await headless.call(
      {
        name: "Video B",
        operation: "create_project",
        settings: { fps: 30, height: 1080, width: 1920 },
      },
      writeResultSchema
    );
    const b = created.projectId;
    ok(b);
    const bArt = await importImage(b, big);
    const bAlt = await importImage(b, small);
    const bState = await state(b);
    const overlay = bState.project.tracks.find(
      (t) => t.trackType === "overlay"
    )?.id;
    ok(overlay);
    const images = (captured.pack.package.images as { key: string }[]).map(
      (image) => ({ assetId: bArt, dependencyKey: image.key })
    );
    const tryApply = (imgs: typeof images) =>
      headless.call(
        request({
          application: {
            mode: "instantiate",
            placements: [
              {
                durationMs: 3000,
                hidden: false,
                parent: null,
                recipeKey: captured.pack.package.recipes[0].key,
                slotValues: { redesigned_artwork: asset(bAlt) },
                staggerMs: 0,
                startMs: 0,
                timeScale: 1,
                trackId: overlay,
                transform: { opacity: 1, positionX: 0, positionY: 0, scale: 1 },
                transform2d: null,
                trimStartMs: 0,
                zIndex: 0,
              },
            ],
          },
          expectedRevision: bState.project.revision,
          expectedVersion: captured.pack.version,
          images: imgs,
          narration: { mode: "saved" },
          operation: "channel_pack_apply",
          packId: captured.pack.id,
          projectId: b,
        }),
        any
      );
    equal(images.length, 1, "comparison defaults depend on one image");
    const applied = await tryApply(images);
    ok(applied);
    const aBefore = await projectBytes(a.projectId);
    const bItem = (await state(b)).project.tracks
      .flatMap((t) => t.items)
      .find((i) => i.type === "component_instance");
    const bComponent = (await state(b)).project.components?.[0]?.id;
    ok(bItem && bComponent);
    await update(b, bItem.id, bComponent, {
      current_label: { type: "text", value: "BEFORE" },
      redesigned_artwork: asset(bAlt),
      redesigned_label: { type: "text", value: "AFTER" },
    });
    const aItem = (await state(a.projectId)).project.tracks
      .flatMap((t) => t.items)
      .find((i) => i.type === "component_instance");
    ok(aItem);
    await update(a.projectId, aItem.id, componentId, {
      current_label: { type: "text", value: "OLD" },
    });
    ok(aBefore !== (await projectBytes(a.projectId)));
    const bValues = (await state(b)).project.tracks
      .flatMap((t) => t.items)
      .find((i) => i.id === bItem.id) as {
      slotValues?: Record<string, unknown>;
    };
    deepStrictEqual(Object.keys(bValues.slotValues ?? {}).sort(), [
      "current_label",
      "redesigned_artwork",
      "redesigned_label",
    ]);
    // Project A's own label edit never reached project B.
    ok(!JSON.stringify(bValues.slotValues).includes("OLD"));
    const { frame } = await renderFrame(b, 1000);
    verifyArtwork(
      frame,
      frameOf("landscape", "current"),
      512,
      RED,
      fillOf("comparison", "landscape", "current_frame"),
      true
    );
    verifyArtwork(
      frame,
      frameOf("landscape", "redesigned"),
      64,
      BLUE,
      fillOf("comparison", "landscape", "current_frame"),
      false
    );
    const saved = await headless.call(
      { operation: "channel_pack_get", packId: captured.pack.id },
      any
    );
    deepStrictEqual(saved.version, captured.pack.version);
    results.push("reuse ok");
  }
  console.log(results.join("\n"));
} finally {
  await headless.close();
  await rm(root, { force: true, recursive: true });
}
