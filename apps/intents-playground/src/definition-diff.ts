// The difference between two published versions of one document, in sections ordered by what
// matters to a signer: the signed message, the guarantees, the inputs, the recipe, the builder, and
// everything else. A string changes word by word. Any other value changes by its path.

export type Change =
  | { kind: "added"; path: string; after: unknown }
  | { kind: "removed"; path: string; before: unknown }
  | { kind: "changed"; path: string; before: unknown; after: unknown };

export type SectionKey = "message" | "guarantees" | "inputs" | "recipe" | "builder" | "other";

export interface SectionDiff {
  key: SectionKey;
  title: string;
  changes: Change[];
}

export interface Segment {
  kind: "same" | "added" | "removed";
  text: string;
}

/// The fields of a version answer that the diff reads.
export interface ComparedVersion {
  document: unknown;
  tier?: number;
  builderPin?: unknown;
}

type Fields = Record<string, unknown>;

const TITLES: Record<SectionKey, string> = {
  message: "Signed message",
  guarantees: "Guarantees and measured outputs",
  inputs: "Inputs and outputs",
  recipe: "Accounts and instructions",
  builder: "Builder program",
  other: "Everything else",
};

const DOCUMENT_FIELDS: Record<Exclude<SectionKey, "builder" | "other">, readonly string[]> = {
  message: ["message", "display"],
  guarantees: ["postConditions", "measured", "measuredOutputs", "accountKinds"],
  inputs: ["inputs", "outputs", "reads", "applies"],
  recipe: ["recipe"],
};

/// The fields that name the version itself, so they always differ.
const IGNORED = ["id", "version"];
const MAX_LCS_CELLS = 250_000;

const isFields = (value: unknown): value is Fields =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const fieldsOf = (value: unknown): Fields => (isFields(value) ? value : {});

const picked = (fields: Fields, keys: readonly string[]): Fields =>
  Object.fromEntries(keys.filter((key) => key in fields).map((key) => [key, fields[key]]));

const omitted = (fields: Fields, keys: readonly string[]): Fields =>
  Object.fromEntries(Object.entries(fields).filter(([key]) => !keys.includes(key)));

/// The builder program of a program recipe and the pin of its index.
function builderOf(version: ComparedVersion): Fields {
  const recipe = fieldsOf(fieldsOf(version.document).recipe);

  return {
    ...(recipe.kind === "program" ? { program: recipe.program } : {}),
    ...(version.builderPin === undefined ? {} : { pin: version.builderPin }),
  };
}

/// The compared fields of each section. The builder section takes the recipe's program.
function sectionFields(version: ComparedVersion): Record<SectionKey, Fields> {
  const document = fieldsOf(version.document);
  const named = Object.values(DOCUMENT_FIELDS).flat();
  const recipe = fieldsOf(document.recipe);
  const ownRecipe = recipe.kind === "program" ? omitted(recipe, ["program"]) : recipe;

  return {
    message: picked(document, DOCUMENT_FIELDS.message),
    guarantees: picked(document, DOCUMENT_FIELDS.guarantees),
    inputs: picked(document, DOCUMENT_FIELDS.inputs),
    recipe: "recipe" in document ? { recipe: ownRecipe } : {},
    builder: builderOf(version),
    other: {
      ...omitted(document, [...named, ...IGNORED]),
      ...(version.tier === undefined ? {} : { tier: version.tier }),
    },
  };
}

export function definitionDiff(from: ComparedVersion, to: ComparedVersion): SectionDiff[] {
  const before = sectionFields(from);
  const after = sectionFields(to);
  const keys = Object.keys(TITLES) as SectionKey[];

  return keys.map((key) => ({
    key,
    title: TITLES[key],
    changes: jsonChanges(before[key], after[key], ""),
  }));
}

/// "Signed message and Inputs and outputs changed." or that nothing changed.
export function diffSummary(sections: readonly SectionDiff[]): string {
  const changed = sections.filter((section) => section.changes.length > 0).map((s) => s.title);
  if (changed.length === 0) return "The two versions hold the same definition.";

  const listed =
    changed.length === 1 ? changed[0] : `${changed.slice(0, -1).join(", ")} and ${changed.at(-1)}`;
  return `Changed: ${listed}. Every other section has no change.`;
}

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);

const joined = (path: string, key: string): string => (path === "" ? key : `${path}.${key}`);

export function jsonChanges(before: unknown, after: unknown, path: string): Change[] {
  if (same(before, after)) return [];

  if (isFields(before) && isFields(after)) {
    const keys = [...new Set([...Object.keys(before), ...Object.keys(after)])];

    return keys.flatMap((key): Change[] => {
      const at = joined(path, key);
      if (!(key in before)) return [{ kind: "added", path: at, after: after[key] }];
      if (!(key in after)) return [{ kind: "removed", path: at, before: before[key] }];

      return jsonChanges(before[key], after[key], at);
    });
  }

  if (Array.isArray(before) && Array.isArray(after)) return arrayChanges(before, after, path);

  return [{ kind: "changed", path, before, after }];
}

/// An element's name, such as an input's, so a path reads `inputs[amount]` and not `inputs[2]`.
const nameOf = (value: unknown): string | null =>
  isFields(value) && typeof value.name === "string" ? value.name : null;

/// The elements that match keep their place. In each run between matches, the removed and the added
/// elements pair up in order, and the rest are removed or added.
function arrayChanges(before: unknown[], after: unknown[], path: string): Change[] {
  const named = [...before, ...after].every((value) => nameOf(value) !== null);
  const keyOf = (value: unknown) => (named ? (nameOf(value) ?? "") : JSON.stringify(value));
  const label = (value: unknown, index: number) =>
    `${path}[${named ? (nameOf(value) ?? index) : index}]`;

  const pairChanges = (pair: Pair): Change[] => {
    if (pair.kind === "removed") {
      const value = before[pair.before];
      return [{ kind: "removed", path: label(value, pair.before), before: value }];
    }

    if (pair.kind === "added") {
      const value = after[pair.after];
      return [{ kind: "added", path: label(value, pair.after), after: value }];
    }

    const value = after[pair.after];
    return jsonChanges(before[pair.before], value, label(value, pair.after));
  };

  return paired(alignment(before.map(keyOf), after.map(keyOf))).flatMap(pairChanges);
}

type Pair =
  | { kind: "both"; before: number; after: number }
  | { kind: "removed"; before: number }
  | { kind: "added"; after: number };

/// The operations in runs: each match alone, and each run of removals and additions between them.
/// The removals and additions of a run pair up in order.
function paired(operations: readonly Operation[]): Pair[] {
  const runs: Operation[][] = [];
  for (const operation of operations) {
    const last = runs.at(-1);
    if (operation.kind === "same" || last === undefined || last[0]?.kind === "same") {
      runs.push([operation]);
    } else {
      last.push(operation);
    }
  }

  return runs.flatMap((run): Pair[] => {
    const removed = run.flatMap((operation) =>
      operation.kind === "removed" ? [operation.before] : []
    );
    const added = run.flatMap((operation) => (operation.kind === "added" ? [operation.after] : []));
    const matched = run.flatMap((operation): Pair[] =>
      operation.kind === "same"
        ? [{ kind: "both", before: operation.before, after: operation.after }]
        : []
    );
    const length = Math.max(removed.length, added.length);
    const changed = Array.from({ length }, (_, position): Pair[] => {
      const from = removed[position];
      const to = added[position];
      if (from !== undefined && to !== undefined)
        return [{ kind: "both", before: from, after: to }];

      return from !== undefined
        ? [{ kind: "removed", before: from }]
        : to !== undefined
          ? [{ kind: "added", after: to }]
          : [];
    });

    return [...matched, ...changed.flat()];
  });
}

type Operation =
  | { kind: "same"; before: number; after: number }
  | { kind: "removed"; before: number }
  | { kind: "added"; after: number };

/// The longest common subsequence of two lists of keys, as operations in order. Past
/// `MAX_LCS_CELLS` it gives up and removes every element, then adds every element.
function alignment(before: readonly string[], after: readonly string[]): Operation[] {
  if (before.length * after.length > MAX_LCS_CELLS) {
    return [
      ...before.map((_, index) => ({ kind: "removed" as const, before: index })),
      ...after.map((_, index) => ({ kind: "added" as const, after: index })),
    ];
  }

  const width = after.length + 1;
  const lengths = new Uint32Array((before.length + 1) * width);
  const at = (i: number, j: number) => lengths[i * width + j] ?? 0;
  for (let i = before.length - 1; i >= 0; i--) {
    for (let j = after.length - 1; j >= 0; j--) {
      lengths[i * width + j] =
        before[i] === after[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
    }
  }

  const operations: Operation[] = [];
  let i = 0;
  let j = 0;
  while (i < before.length || j < after.length) {
    if (i < before.length && j < after.length && before[i] === after[j]) {
      operations.push({ kind: "same", before: i++, after: j++ });
    } else if (i < before.length && (j === after.length || at(i + 1, j) >= at(i, j + 1))) {
      operations.push({ kind: "removed", before: i++ });
    } else {
      operations.push({ kind: "added", after: j++ });
    }
  }

  return operations;
}

/// The words of `before` and `after`, each kept, removed or added. A space or a punctuation mark is a
/// word of its own, so joining the kept and added segments gives `after`.
export function wordDiff(before: string, after: string): Segment[] {
  const words = (text: string) => text.split(/(\s+|[;,:!?()])/).filter((word) => word !== "");
  const from = words(before);
  const to = words(after);
  const segments = alignment(from, to).map(
    (operation): Segment =>
      operation.kind === "removed"
        ? { kind: "removed", text: from[operation.before] ?? "" }
        : { kind: operation.kind, text: to[operation.after] ?? "" }
  );

  const merged: Segment[] = [];
  for (const segment of segments) {
    const last = merged.at(-1);
    if (last?.kind === segment.kind) last.text += segment.text;
    else merged.push({ ...segment });
  }

  return merged;
}

/// The published version before `version`, or `null` when it is the first.
export function previousVersion(
  entries: readonly { version: string; removed: boolean }[],
  version: string
): string | null {
  const published = entries.filter((entry) => !entry.removed).map((entry) => entry.version);
  const position = published.indexOf(version);

  return position > 0 ? (published[position - 1] ?? null) : null;
}
