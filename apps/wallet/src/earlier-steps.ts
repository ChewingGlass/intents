// The steps of a plan before the command in the box (`DESIGN.md`, 4.1). The person finishes a step,
// then writes the next one, whose amounts can read what an earlier step adds.

import { type PlanMember, sourcesOf } from "@intents/command/chain";
import type { Holding } from "@intents/command/model/holdings";
import type { Offered } from "@intents/command/model/offered";
import type { Parsed } from "@intents/command/parse";

import type { WalletState } from "@/data";
import { commandService } from "@/devnet/command-service";
import { tokenNames } from "@/devnet/token-names";
import type { ReadyPreview } from "@/Flow";

export interface EarlierStep {
  /// The command as the person typed it, so the box can take it back.
  text: string;
  member: PlanMember;
  /// The preview of the plan up to this step.
  ready: ReadyPreview;
}

/// The command in the box as an earlier step, or `null` when a later step can read none of its
/// outputs.
export function earlierStep(text: string, parsed: Parsed, ready: ReadyPreview): EarlierStep | null {
  const definition = parsed.action?.definition;
  const intent = ready.planned.intents.at(-1);
  if (definition === undefined || intent === undefined) return null;

  const landedMints = ready.planned.preview.landedMints.at(-1);
  const member = { definition, inputs: intent.inputs, landedMints };
  return sourcesOf(member, 0).length === 0 ? null : { text, member, ready };
}

const addedMints = (member: PlanMember): string[] =>
  sourcesOf(member, 0).flatMap(({ mint }) => (mint === null ? [] : [mint]));

/// An empty holding of each token that `member` adds and `held` lacks, so a next step can name and
/// count the token before the vault holds it. A mint whose decimals the chain does not answer has none.
export async function addedHoldings(
  member: PlanMember,
  held: readonly Holding[],
  offered: Offered
): Promise<Holding[]> {
  const heldMints = held.map((holding) => holding.mint);
  const missing = addedMints(member).filter((mint) => !heldMints.includes(mint));
  if (missing.length === 0) return [];

  // The held mints take part, so an added token cannot take the symbol of a held one.
  const names = await tokenNames(offered, [...heldMints, ...missing]);
  const added = await Promise.all(
    missing.map(async (mint): Promise<Holding[]> => {
      const decimals = await commandService.mintDecimals(mint).catch(() => null);
      return decimals === null ? [] : [{ ...names.info(mint, decimals), amount: 0, units: "0" }];
    })
  );

  return added.flat();
}

/// The wallet with the holdings that the earlier steps add.
export function walletAfter(wallet: WalletState, earlier: readonly EarlierStep[]): WalletState {
  const added = earlier.at(-1)?.ready.added ?? [];

  return added.length === 0 ? wallet : { ...wallet, holdings: [...wallet.holdings, ...added] };
}
