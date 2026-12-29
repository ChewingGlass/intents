// What a command reads of the wallet: the vault that acts, what it holds, its label book, the
// multisigs it belongs to, and the places that its live values name. The wallet's own state holds
// more, and a value of this shape is enough to read, check and prepare any command.

import { short } from "./addresses";
import type { Holding } from "./holdings";
import type { Offered } from "./offered";

export interface LabeledAddress {
  name: string;
  address: string;
  /** The label's kind in the book, such as `wallet` or `vault`. */
  kind: string;
}

export type ProposalForm = "transaction" | "change" | "batch";

/// What the bar offers of a proposal, from the state that the wallet read.
export interface ProposalOffer {
  form: ProposalForm;
  /** The first words of the verbs that the vault can use on it now, such as `approve`. */
  verbs: readonly string[];
  /** The description, with the names that the page shows for its addresses. */
  description: string;
}

/// An open proposal of a multisig, by its index.
export interface Proposal {
  index: string;
  description: string;
  /** Member addresses. The vault's address stands for the vault's owner. */
  approvals: string[];
  offer?: ProposalOffer;
}

/// A multisig that the vault is a member of. The name is its label in the person's own book.
export interface Multisig {
  name: string;
  address: string;
  vault: string;
  threshold: number;
  /** Absent when the wallet did not read them. */
  members?: readonly string[];
  holdings: Holding[];
  proposals: Proposal[];
  /** The list of proposals starts at this index, so an open proposal before it is not in the list. */
  firstListedIndex?: string;
}

export interface Validator {
  vote: string;
  commission: number;
}

export type StakeStatus = "activating" | "active" | "deactivating" | "inactive";

export interface StakeAccount {
  account: string;
  /** The vote account that the stake delegates to. */
  vote: string;
  amount: number;
  status: StakeStatus;
}

/// A held token that is itself a position, such as a liquidity position's mint. An input of
/// `labelKind` takes it. `label` and `detail` say what its read reports.
export interface HeldPosition {
  mint: string;
  labelKind: string;
  label: string;
  detail: string;
}

/// Another wallet of the same owner. `address` is its vault.
export interface Sibling {
  name: string;
  address: string;
}

export interface CommandWallet {
  /// The wallet's system address, which holds the funds and acts for the owner.
  vault: string;
  /// The cluster's measured time of one slot, which converts a duration into slots.
  secondsPerSlot?: number;
  /// The Vector account whose system address is `vault`. It signs its own close and migration.
  vectorAccount?: string;
  holdings: Holding[];
  multisigs: Multisig[];
  validators: Validator[];
  stakes: StakeAccount[];
  positions: HeldPosition[];
  /** The label book: the names that the signed texts print for addresses. */
  book: LabeledAddress[];
  /** What the registry offers, or `null` until the page reads it. */
  offered: Offered | null;
  /// The scope of the current wallet, once the caller knows it.
  ownScope?: string;
  /// The rules of `ownScope`, once the caller reads them.
  ownScopeRules?: readonly string[];
  /// The owner's other wallets, which a slot for one address of any kind offers.
  siblings?: Sibling[];
}

/// A place, such as a validator or a vault, as the page names it: the signer's own label, then a
/// chosen organization's list label, then the short address. No signed text prints a list label.
export function placeName(
  address: string,
  wallet: Pick<CommandWallet, "book" | "offered">
): string {
  const own = wallet.book.find((entry) => entry.address === address)?.name;
  const listed = [...(wallet.offered?.lists.values() ?? [])]
    .flat()
    .find((entry) => entry.address === address)?.label;

  return own ?? listed ?? short(address);
}
