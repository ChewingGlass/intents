// The signed text that opens a new bunker: it names the wallet in its own label book and, when the
// owner chose entries other than the defaults, edits the own scope in the same flow. A bunker that
// joins a shared scope follows it in the same text.

import { type OwnScopeEditRequest, ownScopeEditPlan, type ScopeEditPlan } from "#/own-scope";

const OPEN_INTERFACE = "chewing.glass/bunker.open@^1";
const OPEN_IMPLEMENTATION = "chewing.glass/intents.bunker.open@^1";

/// Added to the rent of the label book and the entries: the network fee and the relay fee of the open text.
export const OPEN_FEE_ALLOWANCE_LAMPORTS = 5_000_000n;

/// The label book's size after its first label, in bytes. The rent of a new book is the rent of this size.
export const LABEL_BOOK_BYTES = 205;

export const bunkerName = (index: number): string => `Bunker ${index}`;

export interface OpenBunkerRequest {
  /// The system wallet of the new Vector wallet. It owns the label book that the open text writes.
  systemWallet: string;
  index: number;
  /// The label. Without it the bunker is named after its index.
  name?: string;
  payer: string;
  /// The own scope and the entries it holds after the open, when they are not the defaults.
  scope?: Omit<OwnScopeEditRequest, "systemWallet" | "payer">;
  /// The own scope, and the shared scope that it follows after the open.
  follow?: { scope: string; follows: string };
}

/// The lamports that the create sends to the system wallet, so that the wallet pays the rent of the
/// open text and its fees: the label book, each added entry, and `OPEN_FEE_ALLOWANCE_LAMPORTS`.
export function openBunkerFunding(rent: {
  labelBook: bigint;
  entry: bigint;
  addedEntries: number;
}): bigint {
  return rent.labelBook + rent.entry * BigInt(rent.addedEntries) + OPEN_FEE_ALLOWANCE_LAMPORTS;
}

/// The plan that the owner signs once: the open step first, then the scope edit, whose widen runs
/// before its narrow, then the follow.
export function openBunkerPlan(request: OpenBunkerRequest): ScopeEditPlan {
  const name = (request.name ?? bunkerName(request.index)).trim();
  if (name === "" || new TextEncoder().encode(name).length > MAX_NAME_BYTES) {
    throw new Error(`A bunker name has 1 to ${MAX_NAME_BYTES} bytes.`);
  }

  const edit = request.scope
    ? ownScopeEditPlan({
        ...request.scope,
        systemWallet: request.systemWallet,
        payer: request.payer,
      })
    : null;

  return {
    spec: "intents@1",
    kind: "plan",
    payers: { fee: request.payer },
    intents: [
      {
        interface: OPEN_INTERFACE,
        implementation: OPEN_IMPLEMENTATION,
        inputs: { owner: request.systemWallet, name },
      },
      ...(edit?.intents ?? []),
      ...(request.follow === undefined
        ? []
        : [
            {
              interface: "chewing.glass/scope.follow@^1",
              implementation: "chewing.glass/intents.scope.follow@^1",
              inputs: { authority: request.systemWallet, ...request.follow },
            },
          ]),
    ],
  };
}

const MAX_NAME_BYTES = 30;
