// Scenario R1 of openspec change add-reveal-comparison-scenes (#212).
import { readFileSync } from "node:fs";
import { Client } from "@modelcontextprotocol/client";
import { InMemoryTransport, McpServer } from "@modelcontextprotocol/server";
import { expect, it } from "vitest";
import owners from "../../../contracts/contract-ownership-v1.json";
import surface from "../../../contracts/mcp-surface-v1.json";
import recipe from "../../../contracts/native-reveal-comparison-v1.json";
import { headlessEditSchema } from "../src/schemas";
import {
  MCP_RESOURCE_URIS,
  registerContextResources,
  registerWorkflowPrompts,
} from "../src/server/context";
import type { ServerDependencies } from "../src/server/shared";
import { restoreNarrationRepairRaw } from "./fixtures/narration-repair-projection";
import {
  hasRevealComparisonAddition,
  REVEAL_COMPARISON_OWNERSHIP,
  REVEAL_COMPARISON_RESOURCE,
  removeRevealComparisonAddition,
  restoreRevealComparisonRaw,
} from "./fixtures/reveal-comparison-projection";

const URI = "opencut://recipes/native-reveal-comparison-v1";
const TERMINAL_HERO = /native-hero-card-v1 recipe JSON:\n\{[\s\S]*\}$/;

const connect = async () => {
  const server = new McpServer({ name: "reveal-comparison", version: "1" });
  // Recipe retrieval must never touch headless or jobs.
  const untouchable = new Proxy(
    {},
    {
      get: () => {
        throw new Error("recipe retrieval touched a runtime dependency");
      },
    }
  );
  registerContextResources(server, {
    headless: untouchable,
    jobs: untouchable,
  } as unknown as ServerDependencies);
  registerWorkflowPrompts(server);
  const client = new Client({ name: "reveal-reader", version: "1" });
  const [s, c] = InMemoryTransport.createLinkedPair();
  await server.connect(s);
  await client.connect(c);
  return { client, server };
};

it("R1 serves the canonical recipe as a read-only resource and names it in the prompt", async () => {
  const { client, server } = await connect();
  try {
    expect(MCP_RESOURCE_URIS.revealComparisonRecipe).toBe(URI);
    const listed = await client.listResources();
    const entry = listed.resources.find((resource) => resource.uri === URI);
    expect(entry?.name).toBe("native-reveal-comparison-v1");
    expect(entry?.mimeType).toBe("application/json");
    const read = await client.readResource({ uri: URI });
    expect(read.contents).toHaveLength(1);
    const [content] = read.contents;
    if (!(content && "text" in content)) {
      throw new Error("Missing recipe text");
    }
    expect(content.mimeType).toBe("application/json");
    expect(JSON.parse(content.text)).toEqual(recipe);
    expect(content.text).toBe(JSON.stringify(recipe));

    const prompt = await client.getPrompt({
      arguments: { projectId: "p", request: "reveal" },
      name: "create_motion_graphics",
    });
    expect(prompt.messages).toHaveLength(1);
    const message = prompt.messages[0]?.content;
    if (message?.type !== "text") {
      throw new Error("Missing guidance");
    }
    expect(message.text).toContain(URI);
    // The recipe itself is not inlined, and the hero JSON stays terminal.
    expect(message.text).not.toContain('"native-reveal-comparison-v1",');
    expect(message.text).toMatch(TERMINAL_HERO);
    expect((await client.listTools()).tools).toEqual([]);
  } finally {
    await client.close();
    await server.close();
  }
});

it("R1 every recipe operation is an existing headless edit with only known placeholders", () => {
  const placeholders = new Set(Object.keys(recipe.placeholders));
  const visit = (value: unknown) => {
    if (typeof value === "string" && value.startsWith("$")) {
      expect(placeholders.has(value), value).toBe(true);
    } else if (Array.isArray(value)) {
      value.forEach(visit);
    } else if (value && typeof value === "object") {
      Object.values(value).forEach(visit);
    }
  };
  for (const scenes of Object.values(recipe.recipes)) {
    for (const variant of Object.values(scenes)) {
      const resolved = JSON.parse(
        JSON.stringify(variant.operations).replace(
          /"\$(overlay|artwork|artwork_alt)"/g,
          (_match, name: string) => `"resolved_${name}"`
        )
      ) as unknown[];
      for (const operation of resolved) {
        expect(headlessEditSchema.safeParse(operation).success).toBe(true);
      }
      visit(variant.operations);
    }
  }
  expect(Object.keys(recipe.recipes)).toEqual([
    "reveal",
    "comparison",
    "verdict",
  ]);
});

it("R1 the only catalog changes are one resource and one ownership category", () => {
  expect(hasRevealComparisonAddition(surface)).toBe(true);
  expect(hasRevealComparisonAddition(owners)).toBe(true);
  expect(owners.categories.nativeRevealComparison).toEqual(
    REVEAL_COMPARISON_OWNERSHIP
  );
  for (const path of [
    "contracts/mcp-surface-v1.json",
    "contracts/contract-ownership-v1.json",
  ]) {
    const raw = readFileSync(
      new URL(`../../../${path}`, import.meta.url),
      "utf8"
    );
    // #210 narration repair landed after #212; strip it first.
    for (const current of [raw, JSON.stringify(JSON.parse(raw))]) {
      const input = restoreNarrationRepairRaw(current);
      const restored = restoreRevealComparisonRaw(input);
      expect(hasRevealComparisonAddition(JSON.parse(restored))).toBe(false);
      expect(restoreRevealComparisonRaw(restored)).toBe(restored);
      expect(JSON.parse(restored)).toEqual(
        removeRevealComparisonAddition(JSON.parse(input))
      );
    }
  }
  const projected = removeRevealComparisonAddition(structuredClone(surface));
  expect(projected.tools).toEqual(surface.tools);
  expect(projected.prompts).toEqual(surface.prompts);
  expect(projected.resources).toHaveLength(surface.resources.length - 1);
});

it("R1 rejects altered, repeated or misplaced additions", () => {
  const altered = structuredClone(surface);
  const entry = altered.resources.find(
    (resource) => resource.name === REVEAL_COMPARISON_RESOURCE.name
  );
  if (!entry) {
    throw new Error("Missing resource entry");
  }
  entry.uriTemplate = "opencut://recipes/other";
  expect(() => removeRevealComparisonAddition(altered)).toThrow();
  const repeated = structuredClone(surface);
  repeated.resources.push({ ...REVEAL_COMPARISON_RESOURCE });
  expect(() => removeRevealComparisonAddition(repeated)).toThrow("Repeated");
  const misplaced = structuredClone(owners) as {
    categories: Record<string, unknown>;
  };
  const { nativeRevealComparison, ...rest } = misplaced.categories;
  misplaced.categories = { nativeRevealComparison, ...rest };
  expect(() => removeRevealComparisonAddition(misplaced)).toThrow("last");
  const widened = structuredClone(owners);
  widened.categories.nativeRevealComparison.consumers.pop();
  expect(() => removeRevealComparisonAddition(widened)).toThrow();
});
