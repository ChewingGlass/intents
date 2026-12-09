// The SOL that a multisig vault must hold when Squads executes a proposal. The registry's stored
// check creates its guard account from the vault's SOL, and `assert_intent` returns that rent to the
// vault after the proposal runs. So a vault that holds no SOL cannot execute even a token send.

import type { Holding } from "@sdp/intents-command/model/holdings";
import { unitsText } from "@sdp/intents-command/model/holdings";

import type { Vote } from "@/model/votes";
import { SOL, SOL_MINT } from "@/tokens";

/// The least size of the guard account: 40 fixed bytes (`registry/src/state/snapshot.rs`) and the 4
/// count bytes of the guards (`guards/src/snapshot.rs`). Its rent is the least that the vault lends.
export const GUARD_ACCOUNT_MIN_BYTES = 44;

export interface VaultShortfall {
  held: bigint;
  needed: bigint;
}

export function solUnits(holdings: readonly Holding[]): bigint {
  return BigInt(holdings.find((holding) => holding.mint === SOL_MINT)?.units ?? "0");
}

/// The vault's SOL and the least that an execution needs, when the vault holds less.
export function vaultShortfall(
  held: bigint,
  guardRent: bigint,
  sent: bigint
): VaultShortfall | null {
  const needed = guardRent + sent;

  return held < needed ? { held, needed } : null;
}

const solText = (lamports: bigint) => `${unitsText(lamports, SOL.decimals)} SOL`;

export function executeRefusal(shortfall: VaultShortfall): string {
  return (
    `The multisig vault holds ${solText(shortfall.held)}. The execution needs at least ` +
    `${solText(shortfall.needed)} in the vault. The check takes the rent of its guard account ` +
    "from the vault and returns it after the proposal runs. Send SOL to the vault, then execute."
  );
}

export function proposeWarning(shortfall: VaultShortfall): string {
  return (
    `The multisig vault holds ${solText(shortfall.held)}. To execute this proposal, the vault ` +
    `must hold at least ${solText(shortfall.needed)}: the SOL that it sends, and the rent of the ` +
    "check's guard account, which returns to the vault. Send SOL to the vault before the execution."
  );
}

export interface FundedVotes<Button> {
  buttons: Button[];
  /// Why the row shows no execute button, when the vault cannot fund the execution.
  refusal: string | null;
}

/// The row's buttons without execute while the vault holds less SOL than the execution needs, so
/// the person reads why before any simulation fails. `votes` are the votes that the proposal's state
/// allows, so the refusal shows before the service answers whether execute fits.
export function fundedVotes<Button extends { vote: Vote }>(
  buttons: Button[],
  votes: readonly Vote[],
  shortfall: VaultShortfall | null
): FundedVotes<Button> {
  if (shortfall === null || !votes.includes("execute")) return { buttons, refusal: null };

  return {
    buttons: buttons.filter((button) => button.vote !== "execute"),
    refusal: executeRefusal(shortfall),
  };
}
