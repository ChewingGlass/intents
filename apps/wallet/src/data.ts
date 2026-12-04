// The wallet's state and actions. The holdings, stakes, positions, label book and multisigs come
// from devnet. The page keeps only which multisigs the person added, and the names they gave them.

import { short } from "./addresses";
import { type GenericAction, type Offered, REFERENCE, words } from "./generic";
import {
  type EarnPosition,
  LIQUID_STAKE_INTERFACE,
  type LiquidStake,
  type StakePosition,
  type StakeTarget,
  stakeTargets,
  type Validator,
} from "./positions";
import type { Coin } from "./pump";
import { type Holding, type MintableToken, TOKENS } from "./tokens";

export interface Contact {
  name: string;
  address: string;
  kind: "person" | "multisig";
}

// biome-ignore lint/security/noSecrets: a public program id.
export const BUNKER_PROGRAM = "BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC";
// biome-ignore lint/security/noSecrets: a public program id.
export const REGISTRY_PROGRAM = "RegioizeT7GLF4w7NvnoxFiBxNwGDL4rVm8a4HV5D8g";

/// The label book starts empty. The person names addresses on the Contacts page.
export const INITIAL_BOOK: Contact[] = [];

/// What a stored proposal does: the intent it states, or the change it makes to the multisig.
export type ProposalEffect =
  | { kind: "transfer"; amount: number; token: string; recipient: string }
  | { kind: "addMember"; member: string }
  | { kind: "described"; text: string };

/// An open proposal. A config proposal changes the multisig, and a vault proposal runs from vault 0.
export interface Proposal {
  index: number;
  stored: "vault" | "config";
  effect: ProposalEffect;
  /** Member addresses. Your vault's address stands for you. */
  approvals: string[];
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

export type CollectibleStandard = "metaplexCore" | "tokenMetadata";

export interface Collectible {
  name: string;
  /** The Core asset, or the Token Metadata NFT's mint. */
  asset: string;
  standard: CollectibleStandard;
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
  liquid: LiquidStake[];
  /** The Pump.fun coins the vault has launched or traded, with their curves. */
  coins: Coin[];
  collectibles: Collectible[];
  /** The held tokens whose mint authority is the vault, so it can mint more of them. */
  mintable: MintableToken[];
  multisigs: MultisigAccount[];
  /** The validators that devnet lists, which staking offers. */
  validators: Validator[];
  /** The label book: the names that the signed texts print for addresses. */
  book: Contact[];
  /** What the registry offers, or `null` until the page reads it. */
  offered: Offered | null;
}

export const INITIAL_WALLET: Omit<WalletState, "vault" | "owner" | "ownerWallet" | "feePayer"> = {
  holdings: [
    { ...TOKENS.SOL, amount: 1.25 },
    { ...TOKENS.USDC, amount: 250 },
  ],
  stakes: [],
  earn: [],
  liquid: [],
  coins: [],
  collectibles: [],
  mintable: [],
  multisigs: [],
  validators: [],
  book: INITIAL_BOOK,
  offered: null,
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
export function landedOnDevnet(title: string, signature: string): Landed {
  return {
    activity: { title, description: `Landed in ${short(signature)}`, time: now(), signature },
    event: `${title}: landed on devnet`,
  };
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
  /** A generic action's typed inputs, by input name. */
  values: Readonly<Record<string, string>>;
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
  values: {},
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
  | "createToken"
  | "mintToken"
  | "propose"
  | "approve"
  | "execute"
  | "addMember"
  | "contact";

/// An action that the page knows how to quote and fill. It shows only when the registry offers its
/// interface (`isOffered`).
export interface CuratedAction {
  id: ActionId;
  title: string;
  interface: string;
  /** Null when a slot picks the implementation: a provider, or a validator or pool. */
  implementation: string | null;
  slots: (keyof Slots)[];
}

export type Action = CuratedAction | GenericAction;

const action = (
  id: ActionId,
  title: string,
  ids: [string, string | null],
  slots: (keyof Slots)[],
  major = 1
): CuratedAction => ({
  id,
  title,
  interface: `chewing.glass/${ids[0]}@^${major}`,
  implementation: ids[1] === null ? null : `chewing.glass/${ids[1]}@1.0.0`,
  slots,
});

export const ACTIONS: CuratedAction[] = [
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
    "createToken",
    "Create a token",
    ["token.create", null],
    ["name", "symbol", "provider", "amount"],
    3
  ),
  action("mintToken", "Mint more tokens", ["token.mint", null], ["amount", "token", "recipient"]),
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

/// The interfaces of the curated actions, without versions.
export const CURATED = new Set(ACTIONS.map((action) => withoutVersion(action.interface)));

/// The interfaces that a curated action or form covers, and the votes, which name a stored
/// proposal that a form cannot pick.
export const COVERED: ReadonlySet<string> = new Set([
  ...CURATED,
  withoutVersion(LIQUID_STAKE_INTERFACE),
  "chewing.glass/multisig.create",
  "chewing.glass/multisig.approveConfig",
  "chewing.glass/multisig.executeConfig",
]);

export function actionOf(id: ActionId): CuratedAction {
  const found = ACTIONS.find((candidate) => candidate.id === id);
  if (found === undefined) throw new Error(`no action ${id}`);
  return found;
}

export const NATIVE_STAKE_IMPLEMENTATION = "chewing.glass/stakeProgram.delegate@1.0.0";

/// "chewing.glass/token.transfer@1.0.0" as "chewing.glass/token.transfer".
export function withoutVersion(reference: string): string {
  return reference.split("@")[0] ?? reference;
}

/// Whether the registry offers an interface or an implementation. Before the page reads the
/// registry, it offers every curated one.
export function isOffered(
  wallet: WalletState,
  reference: string,
  kind: "interface" | "implementation"
): boolean {
  if (wallet.offered === null) return true;

  const offered = kind === "interface" ? wallet.offered.interfaces : wallet.offered.implementations;
  return offered.has(withoutVersion(reference));
}

/// The validators and pools whose implementation the registry offers.
export function offeredStakeTargets(wallet: WalletState): StakeTarget[] {
  return stakeTargets(wallet.validators).filter((target) =>
    isOffered(
      wallet,
      target.kind === "pool" ? target.implementation : NATIVE_STAKE_IMPLEMENTATION,
      "implementation"
    )
  );
}

export function offeredStakeTarget(wallet: WalletState, name: string): StakeTarget | undefined {
  return offeredStakeTargets(wallet).find((target) => target.name === name);
}

/// A generic action's display, filled with what the person typed and what the page fills.
function genericSentence(action: GenericAction, slots: Slots, wallet: WalletState): string {
  const auto = new Map(action.auto.map((input) => [input.name, input.fill]));
  const filled: Record<string, string> = {
    vault: "your vault",
    newKey: "a new account",
    multisig: slots.multisig,
    nextIndex: "the next transaction",
  };

  return action.display.replace(REFERENCE, (_, kind: string, name: string) => {
    if (kind === "outputs") return `the ${words(name)}`;

    const fill = auto.get(name);
    if (fill !== undefined) return filled[fill] ?? "…";

    const typed = slots.values[name] ?? "";
    return typed === "" ? "…" : (contact(typed, wallet)?.name ?? typed);
  });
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

/// A member, as the page shows them: you, a contact's name, or the whole address.
export function memberName(address: string, wallet: WalletState): string {
  return address === wallet.vault
    ? "You"
    : (wallet.book.find((entry) => entry.address === address)?.name ?? address);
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
    case "createToken":
      return slots.symbol;
    default:
      return slots.token;
  }
}

export function stakeOf(wallet: WalletState, slots: Slots): StakePosition | undefined {
  return wallet.stakes.find((stake) => stake.id === slots.position);
}

export function earnedIn(wallet: WalletState, asset: string): number {
  const position = wallet.earn.find((p) => p.asset === asset);
  return position?.value ?? 0;
}

export function coinOf(wallet: WalletState, symbol: string): Coin | undefined {
  return wallet.coins.find((coin) => coin.symbol === symbol);
}

/// The most SOL that Core's create fee takes, which the mint signs as a bound.
export const CORE_MAX_FEE = 0.0011;

export function proposalOf(wallet: WalletState, slots: Slots): Proposal | undefined {
  return multisigOf(wallet, slots)?.proposals.find(
    (proposal) => String(proposal.index) === slots.proposal
  );
}

/// What a proposal does, as a person reads it: "send 25 USDC to alice".
export function summary(proposal: Proposal, wallet: WalletState): string {
  const { effect } = proposal;

  switch (effect.kind) {
    case "transfer":
      return `send ${effect.amount} ${effect.token} to ${shown(effect.recipient, wallet)}`;
    case "addMember":
      return `add ${shown(effect.member, wallet)} as a member`;
    case "described":
      return effect.text;
  }
}

/// A recipient as a sentence shows it: a contact's name, or the whole address. The person decides
/// from this sentence, so it never shortens an address that someone could grind to look the same.
export function shown(recipient: string, wallet: WalletState): string {
  if (recipient === "") return recipient;
  return contact(recipient, wallet)?.name ?? recipient;
}

/// The sentence the action reads as, filled with the slots.
export function sentence(action: Action, slots: Slots, wallet: WalletState): string {
  const stored = proposalOf(wallet, slots);
  const what = stored === undefined ? "…" : summary(stored, wallet);
  const gap = (value: string) => value || "…";

  switch (action.id) {
    case "generic":
      return genericSentence(action, slots, wallet);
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
      return `Earn interest on ${gap(slots.amount)} ${gap(slots.token)} with ${gap(slots.provider)}`;
    case "withdraw":
      return `Withdraw ${gap(slots.amount)} ${gap(slots.token)} from ${gap(slots.provider)}`;
    case "launch":
      return `Launch ${gap(slots.name)} (${gap(slots.symbol)}) on ${gap(slots.provider)} and buy ${gap(slots.amount)} SOL of it`;
    case "mint":
      return `Mint a collectible named ${gap(slots.name)} with ${gap(slots.provider)}`;
    case "createToken":
      return `Create ${gap(slots.name)} (${gap(slots.symbol)}) with ${gap(slots.provider)} and mint ${gap(slots.amount)} of it`;
    case "mintToken":
      return `Mint ${gap(slots.amount)} ${gap(slots.token)} to ${gap(shown(slots.recipient, wallet))}`;
    case "propose":
      return `Propose that ${gap(slots.multisig)} sends ${gap(slots.amount)} ${gap(slots.token)} to ${gap(shown(slots.recipient, wallet))}`;
    case "approve":
      return `Approve: ${what}`;
    case "execute":
      return `Execute: ${what}`;
    case "addMember":
      return `Propose that ${gap(slots.multisig)} adds ${gap(shown(slots.recipient, wallet))} as a member`;
    case "contact":
      return `Name ${gap(slots.recipient)} as ${gap(slots.label)}`;
  }
}
