// The instructions that the service can put before the `Verify` of a send: a registration with each
// guard whose counter the wallet lacks. The fee payer pays them and the text does not name them, so
// the page builds them from its own reads. The service builds the same list
// (`tooling/service/src/services/vectors/guard_setup.rs`).

import { base58 } from "#/encoding";
import type { ReadAccount } from "#/page-account";
import {
  type AddressDeriver,
  type ExpectedInstruction,
  guardCounter,
  guardRegistrations,
  KnownGuard,
  ownScopeAddress,
  SCOPE_GUARD_PROGRAM,
  scopeGuardsOf,
  scopeGuardTargetsOf,
} from "#/vector-create-review";

const FOLLOW_INTERFACE = "solana.org/scope.follow";
/// The offsets of the scope header's `enforcement` and `follows`, after the discriminator.
const ENFORCEMENT_OFFSET = 8 + 74;
const FOLLOWS_OFFSET = 8 + 76;
const ENFORCED = 1;
const NO_SCOPE = base58(new Uint8Array(32));

export interface FollowSetupRequest {
  registry: string;
  /// The plan that the page sent.
  plan: object;
  payer: string;
  systemWallet: string;
}

interface GuardedScope {
  address: string;
  guards: readonly KnownGuard[];
}

/// The registrations that the wallet lacks, in the service's order: with each scope guard of the
/// scope that governs it now, when that scope binds it, then with each guard of the scope that
/// `plan` follows. A guard of the governing scope that is not the scope guard is left out.
export async function followSetup(
  deriver: AddressDeriver,
  readAccount: ReadAccount,
  { registry, plan, payer, systemWallet }: FollowSetupRequest
): Promise<ExpectedInstruction[]> {
  const governing = await bindingScopeOf(deriver, readAccount, registry, systemWallet);
  const followed = followedScopeOf(plan);
  const followedScope =
    followed === null || followed === governing?.address
      ? null
      : { address: followed, guards: await followedGuards(readAccount, registry, followed) };
  const scopes = [governing, followedScope].filter((scope) => scope !== null);
  const lacking = await Promise.all(
    scopes.map(async ({ address, guards }) => {
      const counters = await Promise.all(
        guards.map((guard) => readAccount(guardCounter(deriver, address, guard, systemWallet)))
      );

      return { address, guards: guards.filter((_, at) => counters[at] === null) };
    })
  );

  return lacking.flatMap((scope) => guardRegistrations(deriver, scope, payer, systemWallet));
}

/// The scope that governs the wallet and its scope guards, or `null` when no own scope binds it.
async function bindingScopeOf(
  deriver: AddressDeriver,
  readAccount: ReadAccount,
  registry: string,
  systemWallet: string
): Promise<GuardedScope | null> {
  const own = ownScopeAddress(deriver, registry, systemWallet);
  const account = await readAccount(own);
  if (account === null || account.data[ENFORCEMENT_OFFSET] !== ENFORCED) return null;

  const follows = base58(account.data.slice(FOLLOWS_OFFSET, FOLLOWS_OFFSET + 32));
  const address = follows === NO_SCOPE ? own : follows;
  const scope = address === own ? account : await readAccount(address);
  if (scope === null) throw new Error("The page cannot read the scope that governs the wallet.");

  const guards = scopeGuardTargetsOf(scope, registry)
    .filter(({ program }) => program === SCOPE_GUARD_PROGRAM)
    .map((target) => KnownGuard.of(target));

  return { address, guards };
}

async function followedGuards(
  readAccount: ReadAccount,
  registry: string,
  address: string
): Promise<KnownGuard[]> {
  const account = await readAccount(address);
  if (account === null) throw new Error("The page cannot read the followed scope to review it.");

  return scopeGuardsOf(account, registry);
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
