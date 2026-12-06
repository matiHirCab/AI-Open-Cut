import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterAll, expect, it, vi } from "vitest";
import { loadBridgeConfig } from "../src/config";
import { HeadlessClient } from "../src/headless";
import type { JobTaskContext } from "../src/jobs";
import { NarrationBlocksWorkflow } from "../src/narration-blocks/workflow";
import { NarrationRepairWorkflow } from "../src/narration-repair/workflow";
import {
  narrationProfileSchema,
  projectStateSchema,
  writeResultSchema,
} from "../src/schemas";
import { SpeechApplicationService } from "../src/speech";
import { createNarrationTestProvider } from "./fixtures/narration-blocks-provider";

// #210 native parity: the actual headless core, real PCM WAVs and FFprobe.
// The fake provider alternates 400 ms / 700 ms outputs per request.
const suffix = process.platform === "win32" ? ".exe" : "";
const headlessPath =
  process.env.OPENCUT_HEADLESS_PATH ??
  resolve(
    import.meta.dirname,
    `../../../target/debug/opencut-headless${suffix}`
  );
const ffprobe = process.env.OPENCUT_FFPROBE_PATH ?? "ffprobe";
const available =
  existsSync(headlessPath) && spawnSync(ffprobe, ["-version"]).status === 0;

const cleanups: (() => Promise<unknown>)[] = [];
afterAll(async () => {
  for (const cleanup of cleanups.splice(0).reverse()) {
    // biome-ignore lint/performance/noAwaitInLoops: Close processes before deleting their roots.
    await cleanup();
  }
});

const context = (): JobTaskContext => ({
  markNonCancellable: vi.fn(),
  onProgress: vi.fn(),
  signal: new AbortController().signal,
});

it.runIf(available)(
  "repairs one sentence natively with keep and ripple timing, one undo step and probed media",
  async () => {
    const root = await mkdtemp(join(tmpdir(), "opencut-repair-native-"));
    cleanups.push(() => rm(root, { force: true, recursive: true }));
    const work = join(root, "speech");
    await mkdir(work, { recursive: true });
    const config = loadBridgeConfig({
      OPENCUT_ALLOWED_MEDIA_DIRS: work,
      OPENCUT_EXPORTS_DIR: join(root, "exports"),
      OPENCUT_FFPROBE_PATH: ffprobe,
      OPENCUT_HEADLESS_PATH: headlessPath,
      OPENCUT_PROJECTS_DIR: join(root, "projects"),
      OPENCUT_TTS_WORK_DIR: work,
    });
    const fake = createNarrationTestProvider(work);
    const native = new HeadlessClient(config);
    const speech = new SpeechApplicationService(fake.provider, native, 60_000);
    cleanups.push(async () => {
      await speech.close();
      await native.close();
    });
    const blocks = new NarrationBlocksWorkflow(native, speech);
    const repair = new NarrationRepairWorkflow(native, speech);
    const read = async (id: string) =>
      (
        await native.call(
          { operation: "get_state", projectId: id },
          projectStateSchema
        )
      ).project;

    const profile = await native.call(
      {
        operation: "narration_profile_create",
        settings: {
          language: "en-US",
          name: "Repair parity",
          speed: 1,
          textOptions: {
            chunking: "sentence",
            normalization: "basic",
            pronunciations: [],
            sentencePauseMs: 120,
          },
          voiceId: "contract_voice",
        },
      },
      narrationProfileSchema
    );
    const plan = await blocks.plan({
      boundaries: [3, 5],
      expectedVersion: 1,
      maxTextCharacters: 4096,
      profileId: profile.id,
      sourceText: "A. B.",
    });
    const created = await native.call(
      { name: "Repair parity", operation: "create_project" },
      writeResultSchema
    );
    const { projectId } = created;
    const track = (await read(projectId)).tracks.find(
      (value) => value.trackType === "audio"
    );
    if (!track) {
      throw new Error("Native project missing default audio track");
    }
    const preview = await blocks.preview(plan, context());
    const committed = await blocks.commit(
      {
        expectedRevision: 0,
        groupId: preview.groupId,
        projectId,
        startMs: 100,
        trackId: track.id,
      },
      context()
    );
    const { revision } = committed.write;
    const [first, second] = committed.manifest.blocks;
    if (!(first && second)) {
      throw new Error("Expected two native blocks");
    }
    const probeMs = async (assetId: string) => {
      const asset = (await read(projectId)).assets.find(
        (value) => value.id === assetId
      );
      if (!asset) {
        throw new Error("Repaired asset absent");
      }
      const probe = spawnSync(ffprobe, [
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "json",
        join(
          config.projectsDirectory ?? "",
          projectId,
          asset.projectRelativePath
        ),
      ]);
      expect(probe.status, probe.stderr.toString()).toBe(0);
      const facts: { format: { duration: string } } = JSON.parse(
        probe.stdout.toString()
      );
      return Math.round(Number(facts.format.duration) * 1000);
    };

    // Keep timing, shorter replacement (third synthesis: 400 ms).
    const kept = await repair.prepare(
      {
        blockId: second.id,
        displayText: "Bee there.",
        expectedRevision: revision,
        manifestId: plan.id,
        preview: false,
        projectId,
        timingPolicy: "keep_timing",
      },
      context()
    );
    expect(kept.plan).toMatchObject({
      acceptable: true,
      durationMs: 400,
      movedBlocks: [],
      overflowMs: 0,
      startMs: 500,
      underflowMs: 300,
    });
    expect((await read(projectId)).revision).toBe(revision);
    const accepted = await repair.accept(kept.repairId, revision, context());
    expect(accepted.write.revision).toBe(revision + 1);
    const repaired = await read(projectId);
    const block = repaired.narrationManifests[0]?.blocks[1];
    expect(block).toMatchObject({
      binding: { durationMs: 400, startMs: 500 },
      displayText: "Bee there.",
      id: second.id,
      repair: {
        previousAssetId: second.binding.assetId,
        previousDisplayText: "B.",
        timingPolicy: "keep_timing",
      },
    });
    expect(repaired.narrationManifests[0]?.blocks[0]).toEqual(first);
    expect(await probeMs(accepted.assetId)).toBe(400);

    // One undo step restores the original block.
    const undone = await native.call(
      { expectedRevision: revision + 1, operation: "undo", projectId },
      writeResultSchema
    );
    expect((await read(projectId)).narrationManifests[0]?.blocks[1]).toEqual(
      committed.manifest.blocks[1]
    );

    // Ripple, longer first block (fourth synthesis: 700 ms) moves the second.
    const rippled = await repair.prepare(
      {
        blockId: first.id,
        displayText: "Ay there. ",
        expectedRevision: undone.revision,
        manifestId: plan.id,
        preview: false,
        projectId,
        timingPolicy: "ripple_owned_sequence",
      },
      context()
    );
    expect(rippled.plan).toMatchObject({
      acceptable: true,
      movedBlocks: [{ fromStartMs: 500, toStartMs: 800 }],
      overflowMs: 300,
    });
    const rippledWrite = await repair.accept(
      rippled.repairId,
      undone.revision,
      context()
    );
    const after = await read(projectId);
    expect(
      after.narrationManifests[0]?.blocks.map((value) => [
        value.binding.startMs,
        value.binding.durationMs,
      ])
    ).toEqual([
      [100, 700],
      [800, 700],
    ]);
    expect(after.narrationManifests[0]?.sourceText).toBe("Ay there. B.");
    expect(await probeMs(rippledWrite.assetId)).toBe(700);
    const reopened = await native.call(
      { operation: "open_project", projectId },
      projectStateSchema
    );
    expect(reopened.project.narrationManifests).toEqual(
      after.narrationManifests
    );
    // Preview renders the affected range without writing the project.
    const reviewed = await repair.prepare(
      {
        blockId: second.id,
        displayText: "See there.",
        expectedRevision: reopened.project.revision,
        manifestId: plan.id,
        preview: {
          contextAfterMs: 0,
          contextBeforeMs: 0,
          fps: 2,
          resolution: { height: 36, width: 64 },
        },
        projectId,
        timingPolicy: "keep_timing",
      },
      context()
    );
    expect(
      "artifact" in reviewed && reviewed.artifact.sizeBytes
    ).toBeGreaterThan(0);
    expect(reviewed).toMatchObject({ endMs: 1200, startMs: 800 });
    expect(await read(projectId)).toEqual(reopened.project);
    await repair.discard(reviewed.repairId);
    expect(fake.requests).toHaveLength(5);
  },
  120_000
);
