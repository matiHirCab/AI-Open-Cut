import type {
  McpServer,
  StandardSchemaWithJSON,
} from "@modelcontextprotocol/server";

// Published tool schemas repeat large subtrees (the project state, the edit
// operation union, timeline items). Inlined, tools/list grows to megabytes,
// which MCP clients cannot load into a model context. This module rewrites
// each published JSON Schema so that every repeated schema subtree appears
// once under the root `$defs` and is referenced with `$ref`. Expanding the
// references reproduces the original schema exactly, so validation and the
// canonical MCP catalog are unchanged. Zod still validates every call.

type JsonObject = Record<string, unknown>;

// Keywords whose value is a single subschema (JSON Schema 2020-12).
const SCHEMA_KEYWORDS = new Set([
  "additionalItems",
  "additionalProperties",
  "contains",
  "contentSchema",
  "else",
  "if",
  "items",
  "not",
  "propertyNames",
  "then",
  "unevaluatedItems",
  "unevaluatedProperties",
]);
// Keywords whose value is an array of subschemas.
const SCHEMA_ARRAY_KEYWORDS = new Set([
  "allOf",
  "anyOf",
  "oneOf",
  "prefixItems",
]);
// Keywords whose value maps names to subschemas.
const SCHEMA_MAP_KEYWORDS = new Set([
  "dependentSchemas",
  "patternProperties",
  "properties",
]);

// A reference costs about 25 bytes; smaller subtrees stay inline.
const MIN_SHARED_BYTES = 48;

const isObject = (value: unknown): value is JsonObject =>
  value !== null && typeof value === "object" && !Array.isArray(value);

// Calls `map` on every direct subschema and returns the schema rebuilt from
// the results. Non-schema keywords (const, default, enum, ...) are copied.
const mapSubschemas = (
  schema: JsonObject,
  map: (child: JsonObject) => JsonObject
): JsonObject => {
  const mapChild = (child: unknown) => (isObject(child) ? map(child) : child);
  const result: JsonObject = {};
  for (const [key, value] of Object.entries(schema)) {
    if (SCHEMA_KEYWORDS.has(key)) {
      result[key] = mapChild(value);
    } else if (SCHEMA_ARRAY_KEYWORDS.has(key) && Array.isArray(value)) {
      result[key] = value.map(mapChild);
    } else if (SCHEMA_MAP_KEYWORDS.has(key) && isObject(value)) {
      result[key] = Object.fromEntries(
        Object.entries(value).map(([name, child]) => [name, mapChild(child)])
      );
    } else {
      result[key] = value;
    }
  }
  return result;
};

const forEachSubschema = (
  schema: JsonObject,
  visit: (child: JsonObject) => void
) => {
  mapSubschemas(schema, (child) => {
    visit(child);
    return child;
  });
};

const containsReferenceKeywords = (value: unknown): boolean => {
  if (Array.isArray(value)) {
    return value.some(containsReferenceKeywords);
  }
  if (!isObject(value)) {
    return false;
  }
  return Object.entries(value).some(
    ([key, child]) =>
      key === "$ref" ||
      key === "$defs" ||
      key === "$dynamicRef" ||
      key === "$anchor" ||
      key === "$id" ||
      containsReferenceKeywords(child)
  );
};

/**
 * Returns a schema in which every schema subtree that occurs more than once
 * (and is large enough to be worth it) is moved to the root `$defs` and
 * replaced by `{"$ref": "#/$defs/<name>"}`. The root itself is never replaced.
 * Schemas that already use references or identifiers are returned unchanged,
 * so existing reference resolution is never altered.
 */
export const compactJsonSchema = (schema: JsonObject): JsonObject => {
  if (containsReferenceKeywords(schema)) {
    return schema;
  }
  // Count occurrences, descending only into the first copy of each subtree so
  // nested repeats inside an already-repeated subtree are not over-counted.
  const occurrences = new Map<string, number>();
  const count = (node: JsonObject) => {
    const key = JSON.stringify(node);
    const seen = occurrences.get(key);
    occurrences.set(key, (seen ?? 0) + 1);
    if (seen === undefined) {
      forEachSubschema(node, count);
    }
  };
  forEachSubschema(schema, count);

  const definitions: JsonObject = {};
  const names = new Map<string, string>();
  const rewrite = (node: JsonObject): JsonObject => {
    const key = JSON.stringify(node);
    if ((occurrences.get(key) ?? 0) < 2 || key.length < MIN_SHARED_BYTES) {
      return mapSubschemas(node, rewrite);
    }
    let name = names.get(key);
    if (name === undefined) {
      name = `s${names.size}`;
      names.set(key, name);
      definitions[name] = mapSubschemas(node, rewrite);
    }
    return { $ref: `#/$defs/${name}` };
  };
  const compacted = mapSubschemas(schema, rewrite);
  if (names.size === 0) {
    return schema;
  }
  return { ...compacted, $defs: definitions };
};

type SchemaIo = "input" | "output";

/**
 * Wraps a Standard Schema so that the JSON Schema the MCP SDK publishes for it
 * is compacted (and computed once). Validation, types and vendor metadata are
 * delegated to the original schema unchanged.
 */
export const withCompactJsonSchema = <Schema extends StandardSchemaWithJSON>(
  schema: Schema
): Schema => {
  const standard = schema["~standard"];
  const cache = new Map<string, Record<string, unknown>>();
  const convert =
    (io: SchemaIo) =>
    (options: Parameters<typeof standard.jsonSchema.input>[0]) => {
      const cacheKey = `${io}:${options.target}`;
      let published = cache.get(cacheKey);
      if (published === undefined) {
        published = compactJsonSchema(standard.jsonSchema[io](options));
        cache.set(cacheKey, published);
      }
      return published;
    };
  return {
    "~standard": {
      jsonSchema: { input: convert("input"), output: convert("output") },
      types: standard.types,
      validate: (value: unknown) => standard.validate(value),
      vendor: standard.vendor,
      version: standard.version,
    },
  } as unknown as Schema;
};

/**
 * Makes every tool registered on `server` publish compacted input and output
 * schemas. Call before registering tools.
 */
export const publishCompactToolSchemas = (server: McpServer) => {
  type Register = (
    name: string,
    config: {
      inputSchema?: unknown;
      outputSchema?: unknown;
      [key: string]: unknown;
    },
    callback: unknown
  ) => ReturnType<McpServer["registerTool"]>;
  const register = server.registerTool.bind(server) as Register;
  const compact = (schema: unknown) =>
    isObject(schema) && "~standard" in schema
      ? withCompactJsonSchema(schema as unknown as StandardSchemaWithJSON)
      : schema;
  const compactRegister: Register = (name, config, callback) =>
    register(
      name,
      {
        ...config,
        ...(config.inputSchema === undefined
          ? {}
          : { inputSchema: compact(config.inputSchema) }),
        ...(config.outputSchema === undefined
          ? {}
          : { outputSchema: compact(config.outputSchema) }),
      },
      callback
    );
  server.registerTool = compactRegister as McpServer["registerTool"];
  return server;
};
