// Opening a bunker: the create transaction, then one signed text that names the wallet in its own
// label book and, for an own scope with custom entries, edits the scope. The create sends the
// vault the rent of that text, so opening is one action of the owner.

import {
  LABEL_BOOK_BYTES,
  openBunkerFunding,
  openBunkerPlan,
  permitsBunkerOpen,
} from "@intents/client/open-bunker";
import { scopeEntryChanges } from "@intents/client/own-scope";
import { planIntents, run, signPlanned } from "@/devnet/intent";
import type { OwnerSigner } from "@/devnet/owner";
import type { PostQuantumAccess } from "@/devnet/payer";
import { rentExemption, sleep } from "@/devnet/rpc";
import { ENTRY_LENGTH, readScope } from "@/devnet/scope";
import { fundFromWallet, openWallet, type Session } from "@/devnet/session";
import type { IdentityScope, VectorWallet } from "@/devnet/vector";
import { rememberActiveWallet } from "@/devnet/wallet-records";

const SCOPE_READ_ATTEMPTS = 20;
const SCOPE_READ_MS = 1500;

export interface BunkerOpening {
  index: number;
  scope: IdentityScope;
  /// The entries of the own scope after the open, when they are not the defaults.
  entries?: readonly string[];
  /// The label. Without it the bunker is named after its index.
  name?: string;
}

/// Creates the wallet and opens the bunker. A shared scope that does not permit `bunker.open`
/// gets no open step, so the wallet keeps the label that its index names.
export async function openBunker(
  owner: OwnerSigner,
  opening: BunkerOpening,
  access?: PostQuantumAccess
): Promise<VectorWallet> {
  const { scope, entries } = opening;
  const sharedRules = scope.kind === "shared" ? await scopeRules(scope.address) : null;
  const opens = sharedRules === null || permitsBunkerOpen(sharedRules);
  const funding = opens ? await fundingOf(entries?.length ?? 0) : undefined;
  const wallet = await openWallet(owner, opening.index, scope, access, funding);
  if (!opens) return wallet;

  const session: Session = {
    owner,
    wallet,
    wallets: [wallet],
    ...(access === undefined ? {} : { postQuantum: access }),
  };
  const current = scope.kind === "own" ? await landedRules(wallet.scope.address) : null;
  const entryRent = await rentExemption(ENTRY_LENGTH);
  const added =
    entries === undefined || current === null ? 0 : scopeEntryChanges(current, entries).add.length;
  const plan = openBunkerPlan({
    systemWallet: wallet.vault,
    index: opening.index,
    ...(opening.name === undefined ? {} : { name: opening.name }),
    payer: access?.payer.address ?? owner.address,
    ...(entries === undefined || current === null
      ? {}
      : {
          scope: {
            scope: wallet.scope.address,
            defaults: current,
            entries,
            maxRent: String(BigInt(added) * entryRent),
          },
        }),
  });
  const [first, ...rest] = plan.intents;
  if (first === undefined) return wallet;

  const planned = await planIntents([first, ...rest], session, []);
  const signature = await signPlanned(planned, session);
  await run(planned, session, signature, []);

  return wallet;
}

/// Opens the account at the next free index under `scope`, with its open text, and funds its vault
/// from the owner's wallet when the wallet can. Answers the session that acts as the new account.
export async function openAnotherBunker(
  session: Session,
  scope: IdentityScope,
  name?: string
): Promise<Session> {
  const { owner } = session;
  const taken = session.wallets.filter((wallet) => sharesScope(wallet, scope));
  const index = Math.max(-1, ...taken.map((wallet) => wallet.index)) + 1;
  const wallet = await openBunker(
    owner,
    { index, scope, ...(name === undefined ? {} : { name }) },
    session.postQuantum
  );
  await fundFromWallet(owner, wallet, { onNeedsFunds: () => undefined });
  rememberActiveWallet(owner.address, wallet.address);

  return { ...session, wallet, wallets: [...session.wallets, wallet] };
}

/// Every wallet with an own scope has its own account, so the own scopes share one index line.
function sharesScope(wallet: VectorWallet, scope: IdentityScope): boolean {
  return scope.kind === "own"
    ? wallet.scope.kind === "own"
    : wallet.scope.kind === "shared" && wallet.scope.address === scope.address;
}

async function scopeRules(address: string): Promise<string[]> {
  return (await readScope(address)).rules.map(({ rule }) => rule);
}

/// The lamports that the create sends: the label book, each entry that the open may add, and the fees.
async function fundingOf(addedEntries: number): Promise<bigint> {
  return openBunkerFunding({
    labelBook: await rentExemption(LABEL_BOOK_BYTES),
    entry: await rentExemption(ENTRY_LENGTH),
    addedEntries,
  });
}

/// The rules of an own scope once its account is readable, which can take a few blocks after the
/// wallet lands.
export async function landedRules(address: string): Promise<string[]> {
  for (let attempt = 1; attempt < SCOPE_READ_ATTEMPTS; attempt++) {
    try {
      return await scopeRules(address);
    } catch {
      await sleep(SCOPE_READ_MS);
    }
  }

  return scopeRules(address);
}
