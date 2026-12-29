// The wallet's state. The holdings, stakes, positions, label book and multisigs come from devnet.
// The owner's book names the multisigs that the person follows.

import type { KeptOutput } from "@intents/client/service";

import { short } from "@intents/command/model/addresses";
import type { Holding } from "@intents/command/model/holdings";
import type { Offered } from "@intents/command/model/offered";
import type { HeldPosition, ProposalOffer, Sibling } from "@intents/command/model/wallet";

import type { OwnerKind } from "@/devnet/owner";
import type { StakePosition, Validator, ValuedPosition } from "./positions";

export interface LabeledAddress {
  name: string;
  address: string;
  /** The label's kind in the book, such as `wallet` or `vault`. */
  kind: string;
}

/// A proposal that the page names in words. The words may print an address of `addresses` short.
export interface DescribedProposal {
  kind: "described";
  addresses: string[];
}

/// A stored transaction that the builder refuses to read, such as one with data that it does not
/// know. The builder builds no approval or execution of it.
export interface StaleProposal {
  kind: "stale";
  reason: string;
}

/// A stored transaction that is not one registry `execute`, so no interface says what it does.
export interface UncheckedProposal {
  kind: "unchecked";
}

/// A read of the stored transaction that failed for another reason. The next refresh reads it again.
export interface UnreadProposal {
  kind: "unread";
  reason: string;
}

/// Each proposal reads on its own, so one that does not read leaves the multisig in place.
export type ProposalReading =
  | DescribedProposal
  | StaleProposal
  | UncheckedProposal
  | UnreadProposal;

/// How far a batch is. A batch is one proposal that holds several stored transactions.
export interface BatchProgress {
  /** The member that created the batch. Only this member adds transactions to it. */
  creator: string;
  size: number;
  /** The transactions, from the first, that the vault's onchain review records. `null` when the
   *  review did not read. */
  reviewed: number | null;
  /** The number of the transaction that executes next. `null` when none remains. */
  nextExecution: number | null;
}

/// The votes against a proposal, by member address, and whether its time lock has passed. An older
/// read reports none of them.
export type Voting =
  | { kind: "known"; rejected: string[]; cancelled: string[]; executable: boolean }
  | { kind: "unknown" };

/// An open proposal of a multisig.
export interface Proposal {
  index: string;
  /** The account that holds the proposal's transaction or change. */
  transaction: string;
  /** The status that the proposal list reads, such as `active` or `approved`. */
  status: string;
  /** What the proposal does in words, or the words that say why the page cannot name it. */
  description: string;
  reading: ProposalReading;
  /** Member addresses. */
  approvals: string[];
  voting: Voting;
  /** `null` for a proposal of one transaction or of a change of the multisig. */
  batch: BatchProgress | null;
  /** Set for a proposal that changes the multisig itself, such as its threshold. */
  configures?: true;
  /** What the command bar offers of it, once the page knows the vault's book. */
  offer?: ProposalOffer;
}

/// A multisig that the vault is a member of. The name is its label in the owner's own book.
export interface MultisigAccount {
  name: string;
  address: string;
  vault: string;
  members: string[];
  /** The members that may vote, and those that may execute. */
  voters: string[];
  executors: string[];
  threshold: number;
  /** The seconds between the last approval that a proposal needs and its execution. */
  timeLockSeconds: number;
  holdings: Holding[];
  proposals: Proposal[];
  /** The list holds no proposal before this index, also when one is open. */
  firstListedIndex: string;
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
  /// The Vector account's vault, which holds the funds and acts for the owner.
  vault: string;
  /// The Vector account itself, which signs its own close.
  vectorAccount?: string;
  /// The owner's wallet, which signs only texts.
  owner: string;
  ownerKind: OwnerKind;
  ownerWallet: string;
  holdings: Holding[];
  stakes: StakePosition[];
  /// The tokens that a vault's read values, such as lent assets' shares.
  earn: ValuedPosition[];
  /// The liquid staking tokens, valued in SOL by their pools' reads.
  liquid: ValuedPosition[];
  /// The held tokens that are positions themselves, such as a liquidity position's mint.
  positions: HeldPosition[];
  /// The share tokens that the page lists as positions. `holdings` holds them too, so a command
  /// counts them.
  positionTokens: ReadonlySet<string>;
  collectibles: Collectible[];
  multisigs: MultisigAccount[];
  /** The validators that devnet lists. */
  validators: Validator[];
  /** The label book: the names that the signed texts print for addresses. */
  book: LabeledAddress[];
  /** What the registry offers, or `null` until the page reads it. */
  offered: Offered | null;
  /// The scope of this wallet's guards, which a command that changes a scope offers.
  ownScope?: string;
  /// The rules of `ownScope`, once the page reads them.
  ownScopeRules?: readonly string[];
  /// The cluster's measured time of one slot, which turns a wait into the slots of a builder update.
  secondsPerSlot?: number;
  /// The rules of the denies of the governing scope. The command bar names an action that one blocks.
  scopeDenies?: readonly string[];
  /// The owner's other wallets, which a slot for one address of any kind offers.
  siblings?: Sibling[];
  /// This wallet as the page's wallet list names it.
  self?: Sibling;
}

/// What a landed action adds to the page: an activity entry.
export interface Landed {
  activity: Activity;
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
    kept,
  };
}
