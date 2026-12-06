import { deepStrictEqual } from "node:assert/strict";
import contract from "../../../../contracts/narration-repair-v1.json";

// Exact inverse of the #210 narration sentence repair additions so every
// historical predecessor proof keeps comparing against its pinned catalogs.
// Unrelated drift stays present and is still detected by those proofs.

type Document = Record<string, unknown>;
const BLOCK_PATH = [
  "$defs",
  "ProjectGetStateOutputPropertiesProjectProperties",
  "narrationManifests",
  "items",
  "properties",
  "blocks",
  "items",
  "properties",
] as const;
const VERSION_PATHS = [
  [
    "toolDefinitions",
    "editor_get_status",
    "outputSchema",
    "properties",
    "projectSchemaVersion",
  ],
  [
    "$defs",
    "ProjectGetStateOutputPropertiesProjectProperties",
    "schemaVersion",
  ],
] as const;
const HEADLESS_OPERATIONS = contract.headlessOperations;

const at = (value: Document, path: readonly string[]): Document | undefined => {
  let current: unknown = value;
  for (const key of path) {
    if (!current || typeof current !== "object" || Array.isArray(current)) {
      return undefined;
    }
    current = (current as Document)[key];
  }
  return current && typeof current === "object"
    ? (current as Document)
    : undefined;
};

const hasAdditions = (value: Document): boolean => {
  if (value.projectSchemaVersion === contract.projectSchemaVersion) {
    return true;
  }
  if (value.toolDefinitions) {
    const block = at(value, BLOCK_PATH);
    return (
      (block !== undefined && Object.hasOwn(block, "repair")) ||
      VERSION_PATHS.some(
        (path) => at(value, path)?.const === contract.projectSchemaVersion
      )
    );
  }
  if (Array.isArray(value.operations)) {
    return (value.operations as string[]).some((operation) =>
      HEADLESS_OPERATIONS.includes(operation)
    );
  }
  const categories = value.categories as Document | undefined;
  return (
    categories !== undefined && Object.hasOwn(categories, "narrationRepair")
  );
};

const removeMcpAdditions = (result: Document) => {
  const block = at(result, BLOCK_PATH);
  const versions = VERSION_PATHS.map((path) => at(result, path));
  if (!(block && Object.hasOwn(block, "repair"))) {
    if (versions.some((v) => v?.const === contract.projectSchemaVersion)) {
      throw new Error("Incorrect narration repair addition: missing repair");
    }
    return;
  }
  deepStrictEqual(block.repair, contract.persistedRecordSchema);
  // biome-ignore lint/performance/noDelete: predecessor projection must remove the key completely.
  delete block.repair;
  for (const version of versions) {
    if (!version) {
      throw new Error("Missing narration repair schema marker");
    }
    deepStrictEqual(version.const, contract.projectSchemaVersion);
    version.const = contract.projectSchemaVersion - 1;
  }
};

/** Remove only NR1's schema49 and additive catalog entries. */
export const removeNarrationRepairIntegration = <T>(
  source: T,
  copy = true
): T => {
  if (!source || typeof source !== "object") {
    return source;
  }
  if (!hasAdditions(source as Document)) {
    // Preserve identity when nothing is owned by this change.
    return source;
  }
  const result = (copy ? structuredClone(source) : source) as Document;
  if (result.projectSchemaVersion === contract.projectSchemaVersion) {
    result.projectSchemaVersion = contract.projectSchemaVersion - 1;
  } else if (result.toolDefinitions) {
    removeMcpAdditions(result);
  } else if (Array.isArray(result.operations)) {
    result.operations = (result.operations as string[]).filter(
      (operation) => !HEADLESS_OPERATIONS.includes(operation)
    );
  } else if (result.categories) {
    const categories = result.categories as Document;
    if (Object.hasOwn(categories, "narrationRepair")) {
      // biome-ignore lint/performance/noDelete: predecessor projection must remove the category completely.
      delete categories.narrationRepair;
    }
  }
  return result as T;
};

/** Byte-exact raw inverse; returns the input unchanged without additions. */
// biome-ignore lint/complexity/noExcessiveCognitiveComplexity: One exact raw inverse per owned catalog shape keeps predecessor pins reviewable.
export const restoreNarrationRepairRaw = (input: string): string => {
  const source = JSON.parse(input) as Document;
  const result = removeNarrationRepairIntegration(source);
  if (JSON.stringify(source) === JSON.stringify(result)) {
    return input;
  }
  const pretty = input.includes("\n");
  let raw = input;
  const replaceOnce = (fragment: string, replacement = "") => {
    if (raw.split(fragment).length !== 2) {
      throw new Error("Missing or repeated narration repair fragment");
    }
    raw = raw.replace(fragment, replacement);
  };
  const removeProperty = (key: string, value: unknown, indent: number) => {
    const lines = JSON.stringify({ [key]: value }, null, 2)
      .split("\n")
      .slice(1, -1)
      .map((line) => `${" ".repeat(indent - 2)}${line}`)
      .join("\n");
    const compact = JSON.stringify({ [key]: value }).slice(1, -1);
    for (const fragment of [
      `${lines},\n`,
      `,\n${lines}`,
      `${compact},`,
      `,${compact}`,
    ]) {
      if (raw.includes(fragment)) {
        replaceOnce(fragment);
        return;
      }
    }
    throw new Error("Missing exact narration repair property fragment");
  };
  const current = contract.projectSchemaVersion;
  if (source.projectSchemaVersion === current) {
    const marker = pretty
      ? `"projectSchemaVersion": ${current}`
      : `"projectSchemaVersion":${current}`;
    replaceOnce(marker, marker.replace(`${current}`, `${current - 1}`));
  } else if (Array.isArray(source.operations)) {
    for (const operation of HEADLESS_OPERATIONS) {
      const quoted = `"${operation}",`;
      if (raw.includes(quoted)) {
        replaceOnce(pretty ? `    ${quoted}\n` : quoted);
      } else {
        replaceOnce(pretty ? `,\n    "${operation}"` : `,"${operation}"`);
      }
    }
  } else if (source.categories) {
    removeProperty(
      "narrationRepair",
      (source.categories as Document).narrationRepair,
      4
    );
  } else if (source.toolDefinitions) {
    removeProperty("repair", (at(source, BLOCK_PATH) as Document).repair, 18);
    const pattern = new RegExp(`"const": ?${current}(?=[,}\\s])`, "g");
    const markers = raw.match(pattern) ?? [];
    if (markers.length !== 2) {
      throw new Error("Missing or repeated narration repair MCP marker");
    }
    raw = raw.replace(pattern, (marker) =>
      marker.replace(`${current}`, `${current - 1}`)
    );
  }
  deepStrictEqual(JSON.parse(raw), result);
  return raw;
};
