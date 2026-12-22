// Opening a bunker: the create transaction, then one signed text that names the wallet in its own
// label book and, for custom entries, edits the own scope. A bunker that joins a shared scope
// follows it in the same text. The create sends the vault the rent of that text, so opening is one
// action of the owner.

import { LABEL_BOOK_BYTES, openBunkerFunding, openBunkerPlan } from "@intents/client/open-bunker";
import { scopeEntryChanges } from "@intents/client/own-scope";
import { planIntents, run, signPlanned } from "@/devnet/intent";
import type { OwnerSigner } from "@/devnet/owner";
import type { PostQuantumAccess } from "@/devnet/payer";
import { rentExemption, sleep } from "@/devnet/rpc";
import { ENTRY_LENGTH, readScope } from "@/devnet/scope";
import { fundFromWallet, openWallet, type Session } from "@/devnet/session";
import type { VectorWallet } from "@/devnet/vector";
import { rememberActiveWallet } from "@/devnet/wallet-records";

const SCOPE_READ_ATTEMPTS = 20;
const SCOPE_READ_MS = 1500;

export interface BunkerOpening {
  index: number;
  /// The shared scope that the bunker follows after the open.
  follows?: string;
  /// The entries of the own scope after the open, when they are not the defaults.
  entries?: readonly string[];
  /// The label. Without it the bunker is named after its index.
  name?: string;
}

/// Creates the wallet and opens the bunker. The own scope rules the open text, because the follow
/// applies only when the text runs.
export async function openBunker(
  owner: OwnerSigner,
  opening: BunkerOpening,
  access?: PostQuantumAccess
): Promise<VectorWallet> {
  const { follows, entries } = opening;
  const funding = await fundingOf(entries?.length ?? 0);
  const wallet = await openWallet(owner, opening.index, follows ?? null, access, funding);
  const session: Session = {
    owner,
    wallet,
    wallets: [wallet],
    ...(access === undefined ? {} : { postQuantum: access }),
  };
  const current = await landedRules(wallet.scope.address);
  const entryRent = await rentExemption(ENTRY_LENGTH);
  const added = entries === undefined ? 0 : scopeEntryChanges(current, entries).add.length;
  const plan = openBunkerPlan({
    systemWallet: wallet.vault,
    index: opening.index,
    ...(opening.name === undefined ? {} : { name: opening.name }),
    payer: access?.payer.address ?? owner.address,
    ...(follows === undefined ? {} : { follow: { scope: wallet.scope.address, follows } }),
    ...(entries === undefined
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

/// Opens the account at the next free own index, with its open text, and funds its vault from the
/// owner's wallet when the wallet can. The open text follows `follows`, when the owner names one.
/// Answers the session that acts as the new account.
export async function openAnotherBunker(
  session: Session,
  follows?: string,
  name?: string
): Promise<Session> {
  const { owner } = session;
  const wallet = await openBunker(
    owner,
    {
      index: nextOwnIndex(session.wallets),
      ...(follows === undefined ? {} : { follows }),
      ...(name === undefined ? {} : { name }),
    },
    session.postQuantum
  );
  await fundFromWallet(owner, wallet, { onNeedsFunds: () => undefined });
  rememberActiveWallet(owner.address, wallet.address);

  return { ...session, wallet, wallets: [...session.wallets, wallet] };
}

/// The index after the highest derived index. A migrated wallet keeps an index that another key
/// chose, so it does not count.
export const nextOwnIndex = (wallets: readonly VectorWallet[]): number =>
  Math.max(
    -1,
    ...wallets.filter((wallet) => wallet.origin === "derived").map((wallet) => wallet.index)
  ) + 1;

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
