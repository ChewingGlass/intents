// The instructions that the service can put before the `Verify` of a direct send. The fee payer pays
// them and the text does not name them, so the page builds them from its own reads.

import {
  type AddressDeriver,
  type ExpectedInstruction,
  guardCounter,
  guardRegistrations,
  scopeGuardsOf,
} from "#/vector-create-review";

const FOLLOW_INTERFACE = "chewing.glass/scope.follow";

/// The bytes of an account from the page's own RPC, or `null` when it does not exist.
export type ReadAccount = (address: string) => Promise<Uint8Array | null>;

export interface FollowSetupRequest {
  /// The plan that the page sent.
  plan: object;
  payer: string;
  systemWallet: string;
}

/// The registration with each guard of the scope that `plan` follows whose counter does not exist
/// yet. A plan that follows no scope has none.
export async function followSetup(
  deriver: AddressDeriver,
  readAccount: ReadAccount,
  { plan, payer, systemWallet }: FollowSetupRequest
): Promise<ExpectedInstruction[]> {
  const address = followedScopeOf(plan);
  if (address === null) return [];

  const account = await readAccount(address);
  if (account === null) throw new Error("The page cannot read the followed scope to review it.");

  const guards = scopeGuardsOf(account);
  const counters = await Promise.all(
    guards.map((guard) => readAccount(guardCounter(deriver, address, guard, systemWallet)))
  );
  const missing = guards.filter((_, at) => counters[at] === null);

  return guardRegistrations(deriver, { address, guards: missing }, payer, systemWallet);
}

function followedScopeOf(plan: object): string | null {
  const intents = property(plan, "intents");
  if (!Array.isArray(intents)) return null;

  const followed = intents
    .filter((intent) => {
      const name = property(intent, "interface");

      return typeof name === "string" && name.split("@")[0] === FOLLOW_INTERFACE;
    })
    .map((intent) => property(property(intent, "inputs"), "follows"));

  return followed.find((scope) => typeof scope === "string") ?? null;
}

const property = (value: unknown, name: string): unknown =>
  typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
