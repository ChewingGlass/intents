// The wallet's state. The holdings, stakes, positions, label book and multisigs come from devnet.
// The page keeps only which multisigs the person added, and the names they gave them.

import type { KeptOutput } from "@sdp/intents-client/service";

import { short } from "./addresses";
import type { Offered } from "./model/offered";
import type { StakePosition, Validator, ValuedPosition } from "./positions";
import type { Holding } from "./tokens";

export interface Contact {
  name: string;
  address: string;
  /** The label's kind in the book, such as `wallet` or `vault`. */
  kind: string;
}

// biome-ignore lint/security/noSecrets: a public program id.
export const BUNKER_PROGRAM = "BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC";
// biome-ignore lint/security/noSecrets: a public program id.
export const REGISTRY_PROGRAM = "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g";

/// An open proposal: a change of the multisig in words, or the display of the intent that its
/// stored transaction holds.
export interface Proposal {
  index: number;
  /** The account that holds the proposal's transaction or change. */
  transaction: string;
  description: string;
  /** Member addresses. Your vault's address stands for you. */
  approvals: string[];
}

/// A multisig that the vault is a member of. The name is the person's own label for it.
export interface MultisigAccount {
  name: string;
  address: string;
  vault: string;
  members: string[];
  threshold: number;
  holdings: Holding[];
  proposals: Proposal[];
}

export interface Collectible {
  name: string;
  /** The asset, or the mint of a collectible token. */
  asset: string;
  /** The words of the read implementation that names it, such as "metaplex core". */
  source: string;
  /** The metadata JSON, whose `image` the page shows. */
  uri?: string;
}

/// What the wallet knows: its holdings and positions, the multisigs it belongs to, and its label book.
export interface WalletState {
  /// The bunker's vault, which holds the funds and acts for the owner.
  vault: string;
  /// The owner's wallet, which signs only texts.
  owner: string;
  ownerWallet: string;
  holdings: Holding[];
  stakes: StakePosition[];
  /// The tokens that a vault's read values, such as lent assets' shares.
  earn: ValuedPosition[];
  /// The liquid staking tokens, valued in SOL by their pools' reads.
  liquid: ValuedPosition[];
  collectibles: Collectible[];
  multisigs: MultisigAccount[];
  /** The validators that devnet lists. */
  validators: Validator[];
  /** The label book: the names that the signed texts print for addresses. */
  book: Contact[];
  /** What the registry offers, or `null` until the page reads it. */
  offered: Offered | null;
}

/// What a landed action adds to the page: an activity entry, and the line that says it landed.
export interface Landed {
  activity: Activity;
  event: string;
  /// The outputs that the interfaces give a label kind, such as a new multisig.
  kept: KeptOutput[];
}

export interface Activity {
  title: string;
  description: string;
  time: string;
  /** The transaction, which the vault's history lists once devnet holds it. */
  signature?: string;
}

/// The time of day of an activity, such as `14:05`.
export function now(): string {
  return new Date().toLocaleTimeString("en-US", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

/// What `title` adds to the page once its transaction `signature` lands.
export function landedOnDevnet(title: string, signature: string, kept: KeptOutput[] = []): Landed {
  return {
    activity: { title, description: `Landed in ${short(signature)}`, time: now(), signature },
    event: `${title}: landed on devnet`,
    kept,
  };
}

/// Everything the wallet can name: its label book and its multisigs.
export function contact(
  name: string,
  wallet: Pick<WalletState, "book" | "multisigs">
): Contact | undefined {
  const multisigs = wallet.multisigs.map(
    (m): Contact => ({ name: m.name, address: m.address, kind: "multisig" })
  );
  return [...wallet.book, ...multisigs].find(
    (entry) => entry.name === name || entry.address === name
  );
}

export function named(name: string, wallet: WalletState): string {
  if (name === wallet.vault) return `your bunker vault (${wallet.vault})`;
  const entry = contact(name, wallet);
  return entry === undefined ? name : `${entry.name} (${entry.address})`;
}

/// A place, such as a validator or a vault, as the page names it: the signer's own label, then a
/// chosen organization's list label, then the short address. No signed text prints a list label.
export function placeName(address: string, wallet: Pick<WalletState, "book" | "offered">): string {
  const own = wallet.book.find((entry) => entry.address === address)?.name;
  const listed = [...(wallet.offered?.lists.values() ?? [])]
    .flat()
    .find((entry) => entry.address === address)?.label;

  return own ?? listed ?? short(address);
}

/// A member, as the page shows them: you, a contact's name, or the whole address.
export function memberName(address: string, wallet: WalletState): string {
  return address === wallet.vault
    ? "You"
    : (wallet.book.find((entry) => entry.address === address)?.name ?? address);
}
