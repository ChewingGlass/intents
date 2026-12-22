// The steps of a plan before the command in the box (`DESIGN.md`, 4.1). The person finishes a step,
// then writes the next one, whose amounts can read what an earlier step adds.

import { type PlanMember, sourcesOf } from "@intents/command/chain";
import type { Holding } from "@intents/command/model/holdings";
import type { Parsed } from "@intents/command/parse";

import type { WalletState } from "@/data";
import { commandService } from "@/devnet/command-service";
import type { ReadyPreview } from "@/Flow";
import { shownToken } from "@/TokenMark";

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

  const member = { definition, inputs: intent.inputs };
  return sourcesOf(member, 0).length === 0 ? null : { text, member, ready };
}

const addedMints = (member: PlanMember): string[] =>
  sourcesOf(member, 0).flatMap(({ mint }) => (mint === null ? [] : [mint]));

/// `known` with the decimals of each token that `member` adds and the vault does not hold. A next
/// step cannot send a token whose decimals the chain does not answer.
export async function withAddedDecimals(
  known: Map<string, number>,
  member: PlanMember,
  held: readonly Holding[]
): Promise<Map<string, number>> {
  const missing = addedMints(member).filter(
    (mint) => !known.has(mint) && !held.some((holding) => holding.mint === mint)
  );
  const read = await Promise.all(
    missing.map(async (mint): Promise<[string, number][]> => {
      const decimals = await commandService.mintDecimals(mint).catch(() => null);
      return decimals === null ? [] : [[mint, decimals]];
    })
  );

  return new Map([...known, ...read.flat()]);
}

/// The wallet with an empty holding of each token that only an earlier step adds, so a command can
/// send that token before the vault holds it.
export function walletAfter(wallet: WalletState, earlier: readonly EarlierStep[]): WalletState {
  const added = earlier.flatMap(({ member, ready }) =>
    addedMints(member).flatMap((mint): Holding[] => {
      if (wallet.holdings.some((holding) => holding.mint === mint)) return [];

      const token = shownToken(mint, wallet, [], ready.decimals);
      return token.decimals === null
        ? []
        : [{ ...token, name: token.symbol, decimals: token.decimals, amount: 0, units: "0" }];
    })
  );

  const byMint = new Map(added.map((holding) => [holding.mint, holding]));

  return added.length === 0
    ? wallet
    : { ...wallet, holdings: [...wallet.holdings, ...byMint.values()] };
}
