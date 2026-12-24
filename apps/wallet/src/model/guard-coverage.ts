// Which intents of a scope the scope guard limits. The guard measures the wallet's lamports, its
// token accounts and the native accounts whose lamports it controls. It lets an account of another
// program pass uncounted, so an intent that writes one is outside the guard's limits.

import type { ImplementationDefinition, ListedImplementation } from "@intents/client/service";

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

/// The programs that `document` can write accounts of: its `invokesOnly` programs and the owners of
/// its declared account kinds. `null` when the document states no `invokesOnly`.
export function writtenPrograms(document: ImplementationDefinition): string[] | null {
  const invoked = (document.postConditions ?? []).flatMap((condition) => {
    const programs = condition.invokesOnly;
    return Array.isArray(programs)
      ? [programs.filter((program) => typeof program === "string")]
      : [];
  });
  if (invoked.length === 0) return null;

  const owners = (document.accountKinds ?? []).map((kind) => kind.owner);

  return [...new Set([...invoked.flat(), ...owners])];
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

/// The warning that a guarded scope shows, or `null` when the guard limits every intent of the
/// scope. It names at most `shown` intents.
export function unguardedWarning(intents: readonly UnguardedIntent[], shown = 5): string | null {
  if (intents.length === 0) return null;

  const names = intents.slice(0, shown).map((intent) => intent.implementation);
  const more = intents.length > shown ? `, and ${intents.length - shown} more` : "";

  return `The guard does not limit ${names.join(", ")}${more}. These intents write accounts of programs that the guard cannot measure, so their value is not counted. Value that one of them moves into a counted account offsets a loss of that account in the same transaction.`;
}
