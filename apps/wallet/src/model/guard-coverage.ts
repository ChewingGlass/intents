// Which intents of a scope the scope guard limits. The guard measures the wallet's lamports, its
// token accounts and the native accounts whose lamports it controls. It lets an account of another
// program pass uncounted, so an intent that writes one is outside the guard's limits.

import type { ImplementationDefinition, ListedImplementation } from "@intents/client/service";

import { type Catalog, shortTitleOf, titleOf } from "@/model/publisher-catalog";

/// The programs whose accounts the guard measures or that hold none of the wallet's value: the
/// native programs, the token programs, and the registry, Vector and guard programs of the cluster.
export function measuredPrograms(cluster: readonly string[]): ReadonlySet<string> {
  return new Set([
    "11111111111111111111111111111111",
    "ComputeBudget111111111111111111111111111111",
    "Stake11111111111111111111111111111111111111",
    "Vote111111111111111111111111111111111111111",
    "AddressLookupTab1e1111111111111111111111111",
    "BPFLoaderUpgradeab1e11111111111111111111111",
    // biome-ignore lint/security/noSecrets: a public program id.
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
    // biome-ignore lint/security/noSecrets: a public program id.
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
    // biome-ignore lint/security/noSecrets: a public program id.
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
    // biome-ignore lint/security/noSecrets: a public program id.
    "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr",
    ...cluster,
  ]);
}

/// An intent of the scope that the guard does not limit, and the programs that put it outside.
export interface UnguardedIntent {
  implementation: string;
  /// The programs whose accounts the guard does not measure. Empty when the document states no
  /// `invokesOnly`, so the page cannot tell which programs the intent calls.
  programs: string[];
}

/// The listed implementations that `rule` admits. A rule is `org:<name>`, `interface:<id>@^<major>`
/// or `impl:<id>@<version>`, and limits after it do not change which implementations it admits. An
/// interface rule admits each implementation of the interface, whatever major it implements.
export function admittedBy(
  rule: string,
  listed: readonly ListedImplementation[]
): ListedImplementation[] {
  const [kind, rest = ""] = rule.split(":", 2);
  const [reference = ""] = rest.split(" ");
  const [id, version = ""] = reference.split("@");
  const live = listed.filter((entry) => entry.approved && !entry.paused && entry.shown !== null);

  switch (kind) {
    case "org":
      return live.filter((entry) => entry.organization === id);
    case "interface":
      return live.filter((entry) => entry.interface === id);
    case "impl":
      return live.filter(
        (entry) =>
          entry.id === id &&
          entry.versions.some((listedVersion) => listedVersion.version === version)
      );
    default:
      return [];
  }
}

/// The programs that the instructions of a static recipe call. `null` for a recipe whose
/// instructions the document does not state, such as one that a builder program makes.
function recipePrograms(recipe: ImplementationDefinition["recipe"]): string[] | null {
  if (recipe.kind === "read") return [];

  const instructions: unknown = "instructions" in recipe ? recipe.instructions : null;
  if (recipe.kind !== "static" || !Array.isArray(instructions) || instructions.length === 0)
    return null;

  const programs = instructions.map((instruction: unknown) =>
    typeof instruction === "object" && instruction !== null && "program" in instruction
      ? instruction.program
      : null
  );

  return programs.every((program) => typeof program === "string") ? programs : null;
}

/// The programs that `document` can write accounts of: its `invokesOnly` programs, or the programs
/// of its static recipe, and the owners of its declared account kinds. A read writes none. `null`
/// when the document states neither, so the page cannot tell which programs the intent calls.
export function writtenPrograms(document: ImplementationDefinition): string[] | null {
  const stated = (document.postConditions ?? []).flatMap((condition) => {
    const programs = condition.invokesOnly;
    return Array.isArray(programs)
      ? [programs.filter((program) => typeof program === "string")]
      : [];
  });
  const invoked = stated.length === 0 ? recipePrograms(document.recipe) : stated.flat();
  if (invoked === null) return null;

  const owners = (document.accountKinds ?? []).map((kind) => kind.owner);

  return [...new Set([...invoked, ...owners])];
}

/// Each implementation of `documents` that writes an account the guard does not measure.
export function unguardedIntents(
  documents: readonly ImplementationDefinition[],
  measured: ReadonlySet<string>
): UnguardedIntent[] {
  return documents.flatMap((document) => {
    const written = writtenPrograms(document);
    if (written === null) return [{ implementation: document.id, programs: [] }];

    const programs = written.filter((program) => !measured.has(program));
    return programs.length === 0 ? [] : [{ implementation: document.id, programs }];
  });
}

/// The actions of `intents` by their short titles, each once. An implementation that the catalog
/// does not list, such as a read, shows by its name.
export function unguardedTitles(
  intents: readonly UnguardedIntent[],
  catalog: Catalog | undefined
): string[] {
  const shortTitles = new Map(
    (catalog?.actions ?? []).flatMap((action) =>
      action.providers.map((provider) => [provider.candidate.id, shortTitleOf(action)] as const)
    )
  );

  return [
    ...new Set(
      intents.map(
        (intent) => shortTitles.get(intent.implementation) ?? titleOf(intent.implementation, null)
      )
    ),
  ].sort();
}

/// The warning that a guarded scope shows for the actions of `titles`, or `null` when the guard
/// limits every action of the scope.
export function unguardedWarning(titles: readonly string[]): string | null {
  if (titles.length === 0) return null;

  return titles.length === 1
    ? "The guard does not limit 1 action. It writes to accounts that the guard cannot measure, so the guard does not count the value there. Value that it moves into a counted account also offsets a loss from that account in the same transaction."
    : `The guard does not limit ${titles.length} actions. They write to accounts that the guard cannot measure, so it does not count the value there. Value that one of them moves into a counted account also offsets a loss from that account in the same transaction.`;
}
