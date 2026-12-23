// What an action does, or cannot undo, that its signed text does not say.

import { withoutOrganization } from "@intents/command/model/actions";
import { type Holding, unitsText } from "@intents/command/model/holdings";

type Inputs = Readonly<Record<string, unknown>>;

function closeWarning({ mint }: Inputs, holdings: readonly Holding[]): string | null {
  const held = holdings.find((holding) => holding.mint === mint);
  if (held === undefined || BigInt(held.units) === 0n) return null;

  return `This burns the whole balance, ${unitsText(BigInt(held.units), held.decimals)} ${held.symbol}. Send the tokens away first to keep them.`;
}

const WARNINGS: Readonly<
  Record<string, (inputs: Inputs, holdings: readonly Holding[]) => string | null>
> = {
  "token.close": closeWarning,
  "stake.deactivate": () =>
    "The SOL stays in the stake account. Withdraw it after the stake becomes inactive, usually at the end of the epoch.",
};

/// `holdings` are those of the account that acts.
export function actionWarning(
  interfaceId: string,
  inputs: Inputs,
  holdings: readonly Holding[]
): string | null {
  return WARNINGS[withoutOrganization(interfaceId)]?.(inputs, holdings) ?? null;
}
