// The edits that give an own wallet scope entries other than the registry's defaults.

/// A plan for `prepareVectorIntent`. A Vector text signs all its intents as one atomic flow, so the plan needs one signature.
export interface ScopeEditPlan {
  spec: "intents@1";
  kind: "plan";
  payers: { fee: string };
  intents: ScopeEditIntent[];
}

interface ScopeEditIntent {
  interface: string;
  implementation: string;
  inputs: Record<string, string | string[]>;
}

export interface ScopeEntryChanges {
  /// Entries that the scope lacks.
  add: string[];
  /// Default entries that the scope drops.
  remove: string[];
}

export interface OwnScopeEditRequest {
  /// The system wallet of the Vector wallet. It is the authority of its own scope.
  systemWallet: string;
  /// The own scope address that the create route returns.
  scope: string;
  /// The entries that the registry wrote into the new scope.
  defaults: readonly string[];
  /// The entries that the scope holds after the edit.
  entries: readonly string[];
  /// The external fee payer of the edit transactions.
  payer: string;
  /// The most rent in lamports that a widen can pay. The interface default applies when absent.
  maxRent?: string;
}

const MAX_ENTRY_BYTES = 94;

/// Rules that let the scope run `chewing.glass/scope.widen`: the organization, the interface at any major version, or the implementation at any version.
const WIDEN_RULES: readonly RegExp[] = [
  /^org:chewing\.glass$/,
  /^interface:chewing\.glass\/scope\.widen@\^\d+$/,
  /^impl:chewing\.glass\/intents\.scope\.widen@\d+\.\d+\.\d+$/,
];

export const permitsScopeWiden = (entry: string): boolean =>
  WIDEN_RULES.some((rule) => rule.test(entry));

/// The entries to add and the default entries to remove, in the order of their lists.
export function scopeEntryChanges(
  defaults: readonly string[],
  entries: readonly string[]
): ScopeEntryChanges {
  const wanted = new Set(entries);
  const held = new Set(defaults);

  return {
    add: [...wanted].filter((entry) => !held.has(entry)),
    remove: [...held].filter((entry) => !wanted.has(entry)),
  };
}

/// Refuses an entry set that no later edit can repair, or that the registry refuses.
export function checkOwnScopeEntries(entries: readonly string[]): void {
  if (entries.some((entry) => entry.trim() !== entry || entry === "")) {
    throw new Error("A scope entry is a rule without spaces around it.");
  }

  if (entries.some((entry) => new TextEncoder().encode(entry).length > MAX_ENTRY_BYTES)) {
    throw new Error(`A scope entry has at most ${MAX_ENTRY_BYTES} bytes.`);
  }

  if (new Set(entries).size !== entries.length) {
    throw new Error("A scope entry appears twice.");
  }

  if (!entries.some(permitsScopeWiden)) {
    throw new Error(
      "The scope would hold no entry that permits chewing.glass/scope.widen, so the wallet could never change its scope again."
    );
  }
}

/// The plan that turns the defaults of an own scope into `entries`, or `null` when they are equal.
/// The widen comes first, so the narrow cannot remove the last entry that permits a widen before
/// the added entries exist. One text signs both, and the registry runs them in order.
/// The system wallet pays the rent of added entries, so it needs SOL before the owner signs.
export function ownScopeEditPlan(request: OwnScopeEditRequest): ScopeEditPlan | null {
  checkOwnScopeEntries(request.entries);
  const { add, remove } = scopeEntryChanges(request.defaults, request.entries);
  const authority = request.systemWallet;
  const widen: ScopeEditIntent = {
    interface: "chewing.glass/scope.widen@^1",
    implementation: "chewing.glass/intents.scope.widen@^1",
    inputs: {
      authority,
      scope: request.scope,
      entries: add,
      ...(request.maxRent === undefined ? {} : { maxRent: request.maxRent }),
    },
  };
  const narrow: ScopeEditIntent = {
    interface: "chewing.glass/scope.narrow@^1",
    implementation: "chewing.glass/intents.scope.narrow@^1",
    inputs: { authority, scope: request.scope, remove },
  };
  const intents = [...(add.length === 0 ? [] : [widen]), ...(remove.length === 0 ? [] : [narrow])];

  return intents.length === 0
    ? null
    : { spec: "intents@1", kind: "plan", payers: { fee: request.payer }, intents };
}
