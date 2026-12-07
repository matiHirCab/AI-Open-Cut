import { Client } from "@modelcontextprotocol/client";
import { InMemoryTransport, McpServer } from "@modelcontextprotocol/server";
import { describe, expect, it } from "vitest";
import { z } from "zod/v4";

import { createServer, registerBridgeCapabilities } from "../src/server";
import {
  compactJsonSchema,
  publishCompactToolSchemas,
} from "../src/server/compact-schemas";
import type { ServerDependencies } from "../src/server/shared";

// Budgets for the complete tools/list result. Before compaction it was
// 8,810,062 bytes. Raise only with a reviewed reason; new tools should keep
// their schemas small.
const TOOLS_LIST_BUDGET_BYTES = 1_500_000;
const TOOL_SCHEMA_BUDGET_BYTES = 160_000;

type Json = Record<string, unknown>;

// Independent resolver: replaces every local `#/$defs/<name>` reference with a
// fresh copy of its definition and drops the root `$defs`.
const expandReferences = (root: Json): Json => {
  const definitions = (root.$defs ?? {}) as Record<string, unknown>;
  const expand = (value: unknown, stack: string[]): unknown => {
    if (Array.isArray(value)) {
      return value.map((child) => expand(child, stack));
    }
    if (value === null || typeof value !== "object") {
      return value;
    }
    const node = value as Json;
    if (typeof node.$ref === "string") {
      expect(Object.keys(node)).toEqual(["$ref"]);
      const name = node.$ref.replace("#/$defs/", "");
      expect(Object.hasOwn(definitions, name)).toBe(true);
      expect(stack).not.toContain(name);
      return expand(definitions[name], [...stack, name]);
    }
    return Object.fromEntries(
      Object.entries(node).map(([key, child]) => [key, expand(child, stack)])
    );
  };
  const { $defs: _definitions, ...rest } = root;
  return expand(rest, []) as Json;
};

const listTools = async (server: McpServer) => {
  const client = new Client({ name: "compact-schema-test", version: "1" });
  const [serverTransport, clientTransport] =
    InMemoryTransport.createLinkedPair();
  try {
    await server.connect(serverTransport);
    await client.connect(clientTransport);
    const result = await client.request({ method: "tools/list" });
    return { bytes: Buffer.byteLength(JSON.stringify(result)), result };
  } finally {
    await client.close();
    await server.close();
  }
};

// Registration never calls dependencies; tools/list needs none of them.
const unusedDependencies = {
  session: { activeProjectId: null },
} as unknown as ServerDependencies;

describe("compactJsonSchema", () => {
  const repeated = {
    additionalProperties: false,
    properties: { id: { maxLength: 128, minLength: 1, type: "string" } },
    required: ["id"],
    type: "object",
  };

  it("moves repeated subschemas to $defs and expands back exactly", () => {
    const schema = {
      $schema: "https://json-schema.org/draft/2020-12/schema",
      properties: {
        first: repeated,
        list: { items: { oneOf: [repeated, { type: "null" }] }, type: "array" },
        second: repeated,
      },
      type: "object",
    };
    const compacted = compactJsonSchema(schema) as typeof schema & Json;
    expect(compacted.$defs).toEqual({ s0: repeated });
    expect(compacted.properties.first).toEqual({ $ref: "#/$defs/s0" });
    expect(expandReferences(compacted)).toEqual(schema);
    expect(compactJsonSchema(structuredClone(schema))).toEqual(compacted);
  });

  it("only replaces schema positions, never data such as const or properties maps", () => {
    const value = { a: 1, b: "a long enough constant value to be shared" };
    const schema = {
      properties: {
        left: { properties: { x: repeated }, type: "object" },
        one: { const: value },
        right: { properties: { x: repeated }, type: "object" },
        two: { default: value, type: "object" },
      },
      type: "object",
    };
    const compacted = compactJsonSchema(schema) as typeof schema;
    expect(compacted.properties.one).toEqual({ const: value });
    expect(compacted.properties.two).toEqual({
      default: value,
      type: "object",
    });
    expect(expandReferences(compacted)).toEqual(schema);
  });

  it("leaves small, unique or already-referencing schemas unchanged", () => {
    const small = {
      properties: { a: { type: "string" }, b: { type: "string" } },
      type: "object",
    };
    expect(compactJsonSchema(small)).toBe(small);
    const referencing = {
      $defs: { x: repeated },
      properties: { a: repeated, b: repeated, c: { $ref: "#/$defs/x" } },
      type: "object",
    };
    expect(compactJsonSchema(referencing)).toBe(referencing);
  });
});

describe("published tool schemas", () => {
  it("delegates validation to the registered schema", async () => {
    const server = publishCompactToolSchemas(
      new McpServer({ name: "compact", version: "1" })
    );
    const part = z.object({ id: z.string().min(1).max(128), tag: z.string() });
    server.registerTool(
      "echo",
      {
        inputSchema: z.object({ a: part, b: part }),
        outputSchema: z.object({ a: part, b: part }),
      },
      (input) => ({
        content: [{ text: "ok", type: "text" as const }],
        structuredContent: input,
      })
    );
    const client = new Client({ name: "compact-client", version: "1" });
    const [serverTransport, clientTransport] =
      InMemoryTransport.createLinkedPair();
    try {
      await server.connect(serverTransport);
      await client.connect(clientTransport);
      const { tools } = await client.listTools();
      expect(tools[0]?.inputSchema.properties?.a).toEqual({
        $ref: "#/$defs/s0",
      });
      const ok = { a: { id: "x", tag: "t" }, b: { id: "y", tag: "u" } };
      const result = await client.callTool({ arguments: ok, name: "echo" });
      expect(result.structuredContent).toEqual(ok);
      const rejected = await client
        .callTool({ arguments: { a: ok.a, b: { id: "" } }, name: "echo" })
        .catch((error: unknown) => ({ error }));
      expect(
        "error" in rejected || (rejected as { isError?: boolean }).isError
      ).toBeTruthy();
    } finally {
      await client.close();
      await server.close();
    }
  });

  it("publishes every bridge tool losslessly within the size budget", async () => {
    const reference = new McpServer({ name: "reference", version: "1" });
    registerBridgeCapabilities(reference, unusedDependencies);
    const expanded = await listTools(reference);

    const unused = undefined as never;
    const compacted = await listTools(
      createServer(unused, unused, unused, unused, unused)
    );

    const names = compacted.result.tools.map((tool) => tool.name);
    expect(names).toEqual(expanded.result.tools.map((tool) => tool.name));
    for (const [index, tool] of compacted.result.tools.entries()) {
      const original = expanded.result.tools[index];
      expect(expandReferences(tool.inputSchema), tool.name).toEqual(
        original?.inputSchema
      );
      if (original?.outputSchema === undefined) {
        expect(tool.outputSchema, tool.name).toBeUndefined();
      } else {
        expect(expandReferences(tool.outputSchema as Json), tool.name).toEqual(
          original.outputSchema
        );
      }
      expect({ ...tool, inputSchema: 0, outputSchema: 0 }).toEqual({
        ...original,
        inputSchema: 0,
        outputSchema: 0,
      });
      const schemaBytes =
        JSON.stringify(tool.inputSchema).length +
        JSON.stringify(tool.outputSchema ?? {}).length;
      expect(schemaBytes, tool.name).toBeLessThanOrEqual(
        TOOL_SCHEMA_BUDGET_BYTES
      );
    }
    expect(compacted.bytes).toBeLessThanOrEqual(TOOLS_LIST_BUDGET_BYTES);
    expect(compacted.bytes).toBeLessThan(expanded.bytes / 5);
    // Builds and deep-compares about 10 MB of JSON Schema: about 4.5 s alone
    // on Linux, and it timed out at the 5 s default on the Windows CI runner.
  }, 60_000);
});
