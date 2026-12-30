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

/// `RULE_LEN` of the spec crate: the longest rule, `impl:<organization>/<name>@65535.65535.65535`.
export const MAX_RULE_BYTES = 216;

/// Rules that let the scope run `solana.org/scope.widen`: the organization, the interface at any major version, or the implementation at any version.
const WIDEN_RULES: readonly RegExp[] = [
  /^org:solana\.org$/,
  /^interface:solana\.org\/scope\.widen@\^\d+$/,
  /^impl:solana\.org\/intents\.scope\.widen@\d+\.\d+\.\d+$/,
];

export const permitsScopeWiden = (entry: string): boolean =>
  WIDEN_RULES.some((rule) => rule.test(entry));

/// Rules that name `solana.org/scope.widen` or `solana.org/scope.narrow`, which a bunker needs to
/// change its scope again.
const SCOPE_CHANGE_RULES: readonly RegExp[] = [
  /^org:solana\.org$/,
  /^interface:solana\.org\/scope\.(widen|narrow)@\^\d+$/,
  /^impl:solana\.org\/intents\.scope\.(widen|narrow)@\d+\.\d+\.\d+$/,
];
const RESTRICTION = /^(limit|deny):(\S+)/;

/// The rule of an entry: its text after a `limit:` or `deny:` prefix and before its ` where` limits.
const ruleOf = (entry: string): string =>
  (RESTRICTION.exec(entry)?.[2] ?? entry).split(" where ")[0] ?? "";

/// Whether `entry` is a restriction of the actions that change the scope. A deny of them stops the
/// bunker for ever, and a limit of them can, so both are refused.
export function restrictsScopeChange(entry: string): boolean {
  const rule = RESTRICTION.exec(entry)?.[2];

  return rule !== undefined && SCOPE_CHANGE_RULES.some((pattern) => pattern.test(rule));
}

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
    throw new Error("An entry cannot be empty or start or end with a space.");
  }

  if (entries.some((entry) => new TextEncoder().encode(ruleOf(entry)).length > MAX_RULE_BYTES)) {
    throw new Error(`The rule of an entry has at most ${MAX_RULE_BYTES} bytes.`);
  }

  if (new Set(entries).size !== entries.length) {
    throw new Error("The list has the same entry twice.");
  }

  if (entries.some(restrictsScopeChange)) {
    throw new Error(
      "An entry restricts solana.org/scope.widen or solana.org/scope.narrow. Then the bunker could never change its scope again."
    );
  }

  if (!entries.some(permitsScopeWiden)) {
    throw new Error(
      "Keep an entry that allows solana.org/scope.widen. Without one, the bunker can never change its scope again."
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
    interface: "solana.org/scope.widen@^1",
    implementation: "solana.org/intents.scope.widen@^1",
    inputs: {
      authority,
      scope: request.scope,
      entries: add,
      ...(request.maxRent === undefined ? {} : { maxRent: request.maxRent }),
    },
  };
  const narrow: ScopeEditIntent = {
    interface: "solana.org/scope.narrow@^1",
    implementation: "solana.org/intents.scope.narrow@^1",
    inputs: { authority, scope: request.scope, remove },
  };
  const intents = [...(add.length === 0 ? [] : [widen]), ...(remove.length === 0 ? [] : [narrow])];

  return intents.length === 0
    ? null
    : { spec: "intents@1", kind: "plan", payers: { fee: request.payer }, intents };
}
