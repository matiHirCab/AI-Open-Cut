import { deepStrictEqual } from "node:assert/strict";

/**
 * add-reveal-comparison-scenes (#212) adds exactly one MCP resource and one
 * ownership category. These inverses remove only those additions so every
 * earlier predecessor projection keeps proving its own pinned catalog bytes.
 */
export const REVEAL_COMPARISON_RESOURCE = {
  name: "native-reveal-comparison-v1",
  uriTemplate: "opencut://recipes/native-reveal-comparison-v1",
} as const;

export const REVEAL_COMPARISON_OWNERSHIP = {
  canonical: "contracts/native-reveal-comparison-v1.json",
  consumers: [
    "apps/agent-bridge/src/server/context.ts",
    "crates/editor-core/tests/native_reveal_comparison.rs",
    "apps/agent-bridge/tests/native-reveal-comparison.test.ts",
    "apps/agent-bridge/tests/native-reveal-comparison-workflow.ts",
    "apps/agent-bridge/tests/fixtures/reveal-comparison-projection.ts",
    "apps/agent-bridge/tests/contracts.test.ts",
    "docs/native-reveal-comparison.md",
  ],
} as const;

const CATEGORY = "nativeRevealComparison";

type Document = Record<string, unknown>;

const resourcesOf = (source: unknown): Document[] | undefined => {
  const document = source as Document | null;
  return document &&
    typeof document === "object" &&
    document.toolDefinitions &&
    Array.isArray(document.resources)
    ? (document.resources as Document[])
    : undefined;
};

const categoriesOf = (source: unknown): Document | undefined => {
  const document = source as Document | null;
  const categories = document?.categories;
  return categories && typeof categories === "object"
    ? (categories as Document)
    : undefined;
};

export const hasRevealComparisonAddition = (source: unknown): boolean =>
  Boolean(
    resourcesOf(source)?.some(
      (entry) => entry.name === REVEAL_COMPARISON_RESOURCE.name
    ) || Object.hasOwn(categoriesOf(source) ?? {}, CATEGORY)
  );

/** Remove the #212 additions in place when present; callers decide on copies. */
export const removeRevealComparisonAddition = <T>(source: T): T => {
  const resources = resourcesOf(source);
  if (resources) {
    const matches = resources.filter(
      (entry) => entry.name === REVEAL_COMPARISON_RESOURCE.name
    );
    if (matches.length > 1) {
      throw new Error("Repeated reveal/comparison resource addition");
    }
    if (matches.length === 1) {
      deepStrictEqual(matches[0], REVEAL_COMPARISON_RESOURCE);
      resources.splice(
        resources.findIndex(
          (entry) => entry.name === REVEAL_COMPARISON_RESOURCE.name
        ),
        1
      );
    }
  }
  const categories = categoriesOf(source);
  if (categories && Object.hasOwn(categories, CATEGORY)) {
    deepStrictEqual(categories[CATEGORY], REVEAL_COMPARISON_OWNERSHIP);
    if (Object.keys(categories).at(-1) !== CATEGORY) {
      throw new Error("Reveal/comparison ownership must remain the last entry");
    }
    Reflect.deleteProperty(categories, CATEGORY);
  }
  return source;
};

const pretty = (value: unknown, indent: number) =>
  JSON.stringify(value, null, 2)
    .split("\n")
    .map((line, index) => (index === 0 ? line : `${" ".repeat(indent)}${line}`))
    .join("\n");

/** Raw-byte inverse for pretty or compact catalog text. */
export const restoreRevealComparisonRaw = (input: string): string => {
  const result = JSON.parse(input) as Document;
  if (!hasRevealComparisonAddition(result)) {
    return input;
  }
  removeRevealComparisonAddition(result);
  const fragments = resourcesOf(result)
    ? [
        `    ${pretty(REVEAL_COMPARISON_RESOURCE, 4)},\n`,
        `${JSON.stringify(REVEAL_COMPARISON_RESOURCE)},`,
      ]
    : [
        `,\n    "${CATEGORY}": ${pretty(REVEAL_COMPARISON_OWNERSHIP, 4)}`,
        `,"${CATEGORY}":${JSON.stringify(REVEAL_COMPARISON_OWNERSHIP)}`,
      ];
  const fragment = fragments.find((candidate) => input.includes(candidate));
  if (!fragment || input.split(fragment).length !== 2) {
    throw new Error("Missing or repeated reveal/comparison fragment");
  }
  const raw = input.replace(fragment, "");
  deepStrictEqual(JSON.parse(raw), result);
  return raw;
};
