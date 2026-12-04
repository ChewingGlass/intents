// The wallet's state and actions. The holdings, stakes and positions come from devnet. The label
// book and the multisigs live in the page until they are read from the chain.

import { exampleAddress, short } from "./addresses";
import {
  type EarnPosition,
  earnValue,
  LIQUID_STAKE_INTERFACE,
  type StakePosition,
  stakeTargetOf,
  type Validator,
} from "./positions";
import { providerOf } from "./providers";
import type { Coin } from "./pump";
import { type Holding, TOKENS } from "./tokens";

export interface Contact {
  name: string;
  address: string;
  kind: "person" | "multisig";
}

// biome-ignore lint/security/noSecrets: a public program id.
export const BUNKER_PROGRAM = "Bunk8tgD9xEGsBLgUvHbdVrZDyZbTcD3vPSP1htGTbU9";
// biome-ignore lint/security/noSecrets: a public program id.
export const REGISTRY_PROGRAM = "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g";

/// The label book starts empty. The person names addresses on the Contacts page.
export const INITIAL_BOOK: Contact[] = [];

export interface Transfer {
  amount: number;
  token: string;
  recipient: string;
}

export interface Proposal {
  index: number;
  transfer: Transfer;
  /** Member addresses. Your vault's address stands for you. */
  approvals: string[];
  executed: boolean;
}

/// A Squads multisig that the vault is a member of. The name is the person's own label for it.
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
  asset: string;
}

/// What the wallet knows: its holdings and positions, the multisigs it belongs to, and its label book.
export interface WalletState {
  /// The bunker's vault, which holds the funds and acts for the owner.
  vault: string;
  /// The owner's wallet, which signs only texts.
  owner: string;
  ownerWallet: string;
  /// The page's fee payer, which pays fees and rent.
  feePayer: string;
  holdings: Holding[];
  stakes: StakePosition[];
  earn: EarnPosition[];
  /** The Pump.fun coins the vault has launched or traded, with their curves. */
  coins: Coin[];
  collectibles: Collectible[];
  multisigs: MultisigAccount[];
  /** The validators that devnet lists, which staking offers. */
  validators: Validator[];
  /** The label book: the names that the signed texts print for addresses. */
  book: Contact[];
}

export const INITIAL_WALLET: Omit<WalletState, "vault" | "owner" | "ownerWallet" | "feePayer"> = {
  holdings: [
    { ...TOKENS.SOL, amount: 1.25 },
    { ...TOKENS.USDC, amount: 250 },
  ],
  stakes: [],
  earn: [],
  coins: [],
  collectibles: [],
  multisigs: [],
  validators: [],
  book: INITIAL_BOOK,
};

/// What a landed action adds to the page: an activity entry, and the line that says it landed.
export interface Landed {
  activity: Activity;
  event: string;
}

export interface Activity {
  title: string;
  description: string;
  time: string;
}

/// The values the person fills in. Each action reads only the slots it names.
export interface Slots {
  amount: string;
  token: string;
  /** The token a swap receives. */
  toToken: string;
  recipient: string;
  multisig: string;
  proposal: string;
  label: string;
  /** A validator or a liquid staking pool. */
  stakeWith: string;
  /** The stake position an unstake acts on. */
  position: string;
  /** The protocol that runs a generic action, such as Kamino Lend for earning. */
  provider: string;
  /** The name of a new coin or collectible. */
  name: string;
  symbol: string;
}

export const EMPTY_SLOTS: Slots = {
  amount: "",
  token: "",
  toToken: "",
  recipient: "",
  multisig: "",
  proposal: "",
  label: "",
  stakeWith: "",
  position: "",
  provider: "",
  name: "",
  symbol: "",
};

export type ActionId =
  | "send"
  | "swap"
  | "stake"
  | "unstake"
  | "deposit"
  | "withdraw"
  | "launch"
  | "mint"
  | "propose"
  | "approve"
  | "execute"
  | "addMember"
  | "contact";

/// What the registry on devnet lets this vault do. In the real app these come from the registry's
/// interfaces and their display templates; the mock writes them out.
export interface Action {
  id: ActionId;
  title: string;
  interface: string;
  /** Null when a slot picks the implementation: a provider, or a validator or pool. */
  implementation: string | null;
  slots: (keyof Slots)[];
}

const action = (
  id: ActionId,
  title: string,
  ids: [string, string | null],
  slots: (keyof Slots)[]
): Action => ({
  id,
  title,
  interface: `chewing.glass/${ids[0]}@1.0.0`,
  implementation: ids[1] === null ? null : `chewing.glass/${ids[1]}@1.0.0`,
  slots,
});

export const ACTIONS: Action[] = [
  action(
    "send",
    "Send tokens",
    ["token.transfer", "splToken.transfer"],
    ["amount", "token", "recipient"]
  ),
  action("swap", "Swap tokens", ["token.swap", null], ["amount", "token", "toToken", "provider"]),
  action("stake", "Stake SOL", ["stake.delegate", null], ["amount", "stakeWith"]),
  action("unstake", "Unstake SOL", ["stake.deactivate", "stakeProgram.deactivate"], ["position"]),
  action("deposit", "Earn interest", ["vault.deposit", null], ["amount", "token", "provider"]),
  action("withdraw", "Withdraw", ["vault.withdraw", null], ["amount", "token", "provider"]),
  action(
    "launch",
    "Launch a token",
    ["token.launch", null],
    ["name", "symbol", "provider", "amount"]
  ),
  action("mint", "Mint a collectible", ["collectible.mint", null], ["name", "provider"]),
  action(
    "propose",
    "Propose a payment",
    ["multisig.propose", "squads.v4.propose"],
    ["multisig", "amount", "token", "recipient"]
  ),
  action(
    "approve",
    "Approve a proposal",
    ["multisig.approve", "squads.v4.approve"],
    ["multisig", "proposal"]
  ),
  action(
    "execute",
    "Execute a proposal",
    ["multisig.execute", "squads.v4.execute"],
    ["multisig", "proposal"]
  ),
  action(
    "addMember",
    "Propose a member",
    ["multisig.proposeAddMember", "squads.v4.proposeAddMember"],
    ["multisig", "recipient"]
  ),
  action("contact", "Name an address", ["labels.add", "sdp.labels.add"], ["recipient", "label"]),
];

export function actionOf(id: ActionId): Action {
  const found = ACTIONS.find((candidate) => candidate.id === id);
  if (found === undefined) throw new Error(`no action ${id}`);
  return found;
}

export const NATIVE_STAKE_IMPLEMENTATION = "chewing.glass/stakeProgram.delegate@1.0.0";

/// The interface and implementation the slots select. Staking with a pool is liquid staking. The
/// implementation is "" until the slots pick one.
export function registryEntry(
  action: Action,
  slots: Slots,
  wallet: WalletState
): { interface: string; implementation: string } {
  const target = stakeTargetOf(wallet.validators, slots.stakeWith);
  if (action.id === "stake") {
    if (target?.kind === "pool")
      return { interface: LIQUID_STAKE_INTERFACE, implementation: target.implementation };
    return {
      interface: action.interface,
      implementation: target === undefined ? "" : NATIVE_STAKE_IMPLEMENTATION,
    };
  }

  return {
    interface: action.interface,
    implementation:
      action.implementation ?? providerOf(action, slots, wallet)?.implementation ?? "",
  };
}

/// Everything the wallet can name: its label book and its multisigs.
export function contact(name: string, wallet: WalletState): Contact | undefined {
  const multisigs = wallet.multisigs.map(
    (m): Contact => ({ name: m.name, address: m.address, kind: "multisig" })
  );
  return [...wallet.book, ...multisigs].find(
    (entry) => entry.name === name || entry.address === name
  );
}

export function named(name: string, wallet: WalletState): string {
  if (name === wallet.vault) return `your bunker vault (${short(wallet.vault)})`;
  const entry = contact(name, wallet);
  return entry === undefined ? short(name) : `${entry.name} (${short(entry.address)})`;
}

/// A member, as the page shows them.
export function memberName(address: string, wallet: WalletState): string {
  return address === wallet.vault
    ? "You"
    : (wallet.book.find((entry) => entry.address === address)?.name ?? short(address));
}

export function multisigOf(wallet: WalletState, slots: Slots): MultisigAccount | undefined {
  return wallet.multisigs.find((multisig) => multisig.name === slots.multisig);
}

/// The holdings that the action spends from, and what to call them.
export function spentFrom(
  action: Action,
  wallet: WalletState,
  slots: Slots
): { holdings: Holding[]; owner: string } {
  return action.id === "propose"
    ? { holdings: multisigOf(wallet, slots)?.holdings ?? [], owner: `${slots.multisig}'s vault 0` }
    : { holdings: wallet.holdings, owner: "your vault" };
}

/// The token the amount slot counts, or "" until the slots say.
export function amountUnit(action: Action, slots: Slots): string {
  switch (action.id) {
    case "stake":
    case "launch":
      return "SOL";
    default:
      return slots.token;
  }
}

export function stakeOf(wallet: WalletState, slots: Slots): StakePosition | undefined {
  return wallet.stakes.find((stake) => stake.id === slots.position);
}

export function earnedIn(wallet: WalletState, asset: string): number {
  const position = wallet.earn.find((p) => p.asset === asset);
  return position === undefined ? 0 : earnValue(position);
}

export function coinOf(wallet: WalletState, symbol: string): Coin | undefined {
  return wallet.coins.find((coin) => coin.symbol === symbol);
}

/// Where the page hosts a new coin's or collectible's metadata JSON.
export function metadataUri(kind: "coins" | "collectibles", name: string): string {
  return `https://chewing.glass/${kind}/${encodeURIComponent(name.trim().toLowerCase().replace(/\s+/g, "-"))}.json`;
}

/// The most SOL that Core's create fee takes, which the mint signs as a bound.
export const CORE_MAX_FEE = 0.0011;

/// A new Metaplex Core asset's address. Its builder makes a fresh keypair, so two mints never share one.
export function collectibleAddress(wallet: WalletState, name: string): string {
  return exampleAddress(`core-${name}-${wallet.collectibles.length}`);
}

export function proposalOf(wallet: WalletState, slots: Slots): Proposal | undefined {
  return multisigOf(wallet, slots)?.proposals.find(
    (proposal) => String(proposal.index) === slots.proposal
  );
}

/// What a proposal does, as a person reads it: "send 25 USDC to alice".
export function summary(transfer: Transfer): string {
  return `send ${transfer.amount} ${transfer.token} to ${transfer.recipient}`;
}

/// A recipient as a sentence shows it: a contact's name, or a pasted address in short.
export function shown(recipient: string, wallet: WalletState): string {
  if (recipient === "") return recipient;
  return contact(recipient, wallet)?.name ?? (recipient.length > 30 ? short(recipient) : recipient);
}

/// The sentence the action reads as, filled with the slots.
export function sentence(action: Action, slots: Slots, wallet: WalletState): string {
  const stored = proposalOf(wallet, slots);
  const what = stored === undefined ? "…" : summary(stored.transfer);
  const gap = (value: string) => value || "…";

  switch (action.id) {
    case "send":
      return `Send ${gap(slots.amount)} ${gap(slots.token)} to ${gap(shown(slots.recipient, wallet))}`;
    case "swap":
      return `Swap ${gap(slots.amount)} ${gap(slots.token)} for ${gap(slots.toToken)} on ${gap(slots.provider)}`;
    case "stake":
      return `Stake ${gap(slots.amount)} SOL with ${gap(slots.stakeWith)}`;
    case "unstake": {
      const stake = stakeOf(wallet, slots);
      return stake === undefined
        ? "Unstake …"
        : `Unstake ${stake.amount} SOL from ${stake.validator}`;
    }
    case "deposit":
      return `Earn on ${gap(slots.amount)} ${gap(slots.token)} with ${gap(slots.provider)}`;
    case "withdraw":
      return `Withdraw ${gap(slots.amount)} ${gap(slots.token)} from ${gap(slots.provider)}`;
    case "launch":
      return `Launch ${gap(slots.name)} (${gap(slots.symbol)}) on ${gap(slots.provider)} and buy ${gap(slots.amount)} SOL of it`;
    case "mint":
      return `Mint a collectible named ${gap(slots.name)} with ${gap(slots.provider)}`;
    case "propose":
      return `Propose that ${gap(slots.multisig)} sends ${gap(slots.amount)} ${gap(slots.token)} to ${gap(shown(slots.recipient, wallet))}`;
    case "approve":
      return `Approve: ${what}`;
    case "execute":
      return `Execute: ${what}`;
    case "addMember":
      return `Propose that ${gap(slots.multisig)} adds ${gap(shown(slots.recipient, wallet))} as a member`;
    case "contact":
      return `Name ${slots.recipient === "" ? "…" : short(slots.recipient)} as ${gap(slots.label)}`;
  }
}
