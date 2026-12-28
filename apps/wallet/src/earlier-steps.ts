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

/// A step of the plan before the command in the box. `text` is the command as the person typed it,
/// so the box can take it back.
export type EarlierStep =
  | { kind: "planning"; text: string; member: PlanMember }
  | {
      kind: "planned";
      text: string;
      member: PlanMember;
      /// The preview of the plan up to this step.
      ready: ReadyPreview;
    }
  | {
      kind: "failed";
      text: string;
      problems: string[];
      /// `command` when the command itself has a problem, which can go when the wallet's state
      /// loads. `plan` when the service refused the plan.
      cause: "command" | "plan";
    };

/// The command as a step that waits for its plan. Its member names the outputs that a later step
/// can read, and holds no inputs until the plan answers.
export function planningStep(text: string, parsed: Parsed): EarlierStep | null {
  const definition = parsed.action?.definition;
  if (definition === undefined) return null;

  return { kind: "planning", text, member: { definition, inputs: {}, planning: true } };
}

/// The planned command in the box as an earlier step. A step whose outputs no later step can read is
/// still a step: the plan only signs it in the same text.
export function earlierStep(text: string, parsed: Parsed, ready: ReadyPreview): EarlierStep | null {
  const definition = parsed.action?.definition;
  const intent = ready.planned.intents.at(-1);
  if (definition === undefined || intent === undefined) return null;

  const measuredMints = ready.planned.preview.measuredMints.at(-1);
  return {
    kind: "planned",
    text,
    member: { definition, inputs: intent.inputs, measuredMints },
    ready,
  };
}

/// The members that a later step reads. A step that failed has none.
export function membersOf(earlier: readonly EarlierStep[]): PlanMember[] {
  return earlier.flatMap((step) => {
    switch (step.kind) {
      case "planning":
      case "planned":
        return [step.member];
      case "failed":
        return [];
      default:
        return step satisfies never;
    }
  });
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
  const last = earlier.at(-1);
  const added = last?.kind === "planned" ? last.ready.added : [];

  return added.length === 0 ? wallet : { ...wallet, holdings: [...wallet.holdings, ...added] };
}
