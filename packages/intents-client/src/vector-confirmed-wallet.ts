// The Vector wallets of an owner's key. The service lists them, and the page confirms each one from
// the key itself or from the chain, so the service cannot name another key's wallet as the owner's.

import { type VectorWalletIdentity, type Verifier, VerifyError } from "@intents/verifier";
import { equal } from "#/bytes";
import { fromBase64 } from "#/encoding";
import type { ReadAccount } from "#/page-account";
import { persisted } from "#/persisted";
import type { WalletCard } from "#/service-types";
import {
  type CreateOwner,
  deriveVectorWallet,
  type OwnerKey,
  ownerKey,
  ownScopeAddress,
  vectorProgramsOf,
} from "#/vector-create-review";
import { discoverVectorWallets } from "#/vector-routes";

const DISCOVER_THROUGH = 99;

/// The chain as the page reads it, without the service.
export interface WalletChain {
  verifier: Pick<Verifier, "programAddress" | "vectorWallet">;
  readAccount: ReadAccount;
  /// The name of the cluster, such as `devnet`.
  cluster: string;
}

/// A `derived` wallet has the address that the owner's key derives. A `migrated` wallet started
/// under another key, and its account now stores the owner's key.
export type WalletOrigin = "derived" | "migrated";

interface WalletFields {
  address: string;
  systemWallet: string;
  scope: string;
  index: number;
  origin: WalletOrigin;
}

/// A wallet that the owner's key controls. Each field comes from the page's derivation or from the
/// account, and none from the service.
export class ConfirmedWallet implements WalletFields {
  readonly address: string;
  readonly systemWallet: string;
  readonly scope: string;
  readonly index: number;
  readonly origin: WalletOrigin;
  declare protected readonly checked: true;

  private constructor({ address, systemWallet, scope, index, origin }: WalletFields) {
    this.address = address;
    this.systemWallet = systemWallet;
    this.scope = scope;
    this.index = index;
    this.origin = origin;
  }

  /// The wallet that `claim` names, or `null` when the owner's key does not control it.
  static async of(
    chain: WalletChain,
    owner: CreateOwner,
    claim: Pick<WalletCard, "address" | "index">
  ): Promise<ConfirmedWallet | null> {
    const programs = vectorProgramsOf(chain.cluster);
    if (programs === null) throw new Error("The page knows no Vector programs on this chain.");

    const own = { kind: "own" } as const;
    const derived = await deriveVectorWallet(chain.verifier, programs, owner, own, claim.index);
    const scopeOf = (systemWallet: string) =>
      ownScopeAddress(chain.verifier, programs.registry, systemWallet);
    if (derived.wallet === claim.address) {
      return new ConfirmedWallet({
        address: derived.wallet,
        systemWallet: derived.systemWallet,
        scope: scopeOf(derived.systemWallet),
        index: claim.index,
        origin: "derived",
      });
    }

    const stored = await storedWallet(chain, claim.address);
    if (stored === null || !holdsKey(stored, ownerKey(programs, owner))) return null;

    return new ConfirmedWallet({
      address: claim.address,
      systemWallet: stored.systemWallet,
      scope: scopeOf(stored.systemWallet),
      index: stored.index,
      origin: "migrated",
    });
  }
}

export const MIGRATED_WALLET_WARNING =
  "This wallet moved to your key from another key. Another key can control this wallet's limits.";

const RECORDED_LIMIT = 50;

const recordedList = (owner: string) =>
  persisted(`intents:vector-wallets:${owner}`, {
    parse: (value) => {
      if (!Array.isArray(value)) throw new Error("expected a list");

      return value.filter((entry): entry is string => typeof entry === "string");
    },
  });

/// The Vector wallets that this browser created or used for `owner`, the latest first. Every page of
/// this origin shares the list. A blocked storage leaves it empty.
export const recordedWallets = (owner: string): string[] => recordedList(owner).read() ?? [];

export function recordWallet(owner: string, wallet: string): void {
  recordedList(owner).write(
    [wallet, ...recordedWallets(owner).filter((entry) => entry !== wallet)].slice(0, RECORDED_LIMIT)
  );
}

/// Whether a page may act as the wallet, or fund it, before the owner selects it. Anyone can migrate
/// a wallet to a victim's key and keep its limits, so a migrated wallet must be in `recorded`.
export const startsAutomatically = (
  wallet: Pick<ConfirmedWallet, "address" | "origin">,
  recorded: readonly string[]
): boolean => wallet.origin === "derived" || recorded.includes(wallet.address);

async function storedWallet(
  { verifier, readAccount, cluster }: WalletChain,
  address: string
): Promise<VectorWalletIdentity | null> {
  const account = await readAccount(address);
  if (account === null) return null;

  try {
    return verifier.vectorWallet({ cluster, address, ...account });
  } catch (error) {
    if (error instanceof VerifyError && error.code === "vectorWallet") return null;

    throw error;
  }
}

const holdsKey = (stored: VectorWalletIdentity, owner: OwnerKey): boolean =>
  stored.verifier === owner.verifier && equal(fromBase64(stored.key), owner.key);

/// The wallets among `claims` that the owner's key controls, in the order of the service.
export async function confirmedWallets(
  chain: WalletChain,
  owner: CreateOwner,
  claims: readonly Pick<WalletCard, "address" | "index">[]
): Promise<ConfirmedWallet[]> {
  const checked = await Promise.all(claims.map((claim) => ConfirmedWallet.of(chain, owner, claim)));

  return checked.filter((wallet) => wallet !== null);
}

/// The wallets of an Ed25519 owner that the service finds and the page confirms. `recorded` names
/// the wallets that this browser created or used.
export async function discoverConfirmedWallets(
  service: string,
  chain: WalletChain,
  owner: string,
  recorded: string[]
): Promise<ConfirmedWallet[]> {
  const found = await discoverVectorWallets(service, {
    owner,
    through: DISCOVER_THROUGH,
    wallets: recorded,
  });

  return confirmedWallets(chain, { scheme: "ed25519", key: owner }, found.wallets);
}
