import type { ChainedInput } from "@intents/client/service";
import type { CommandContext } from "@intents/command/context";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";

import type { WalletState } from "@/data";
import type { EarlierStep } from "@/earlier-steps";
import type { ReadyPreview } from "@/Flow";
import { nameText, shownName } from "@/names";
import { shownToken, TokenMark, unitsQuantity } from "@/TokenMark";

/// The finished steps above the box. Only the last one can change, because a later step reads an
/// earlier one by its position.
export function EarlierSteps(props: {
  steps: readonly EarlierStep[];
  onEditLast: (() => void) | null;
}) {
  if (props.steps.length === 0) return null;

  return (
    <div className="flex flex-wrap items-center justify-between gap-sm">
      <ol aria-label="Earlier steps" className="flex min-w-0 flex-col gap-2xs type-body-sm">
        {props.steps.map((step, position) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: a step's position in the plan is its identity.
          <li key={position} className="wrap-anywhere">
            <span className="text-subtle">Step {position + 1}</span> {step.text}
          </li>
        ))}
      </ol>
      {props.onEditLast !== null && (
        <Button variant="ghost" size="sm" onClick={props.onEditLast}>
          Edit step {props.steps.length}
        </Button>
      )}
    </div>
  );
}

/// Each amount that a step reads from an earlier one, which stays inside the plan. The reference is
/// what the owner signs. The estimate is the service's, and the text does not state it.
export function ChainedAmounts(props: {
  ready: ReadyPreview;
  context: CommandContext<WalletState>;
}) {
  const { wallet } = props.context;
  const { chained } = props.ready.planned.preview;
  const row = ({ from, estimate }: ChainedInput, position: number) => {
    const token = shownToken(estimate.mint, wallet, [], props.ready.decimals);
    const name = nameText(shownName(estimate.mint, wallet));

    return (
      <List.Item key={`${from.intent}-${from.output}`}>
        <List.Media>
          <TokenMark token={token} size="md" />
        </List.Media>
        <List.Content>
          <List.Description>Step {position + 1} · Spends</List.Description>
          <List.Title className="type-body-lg-strong wrap-anywhere">
            All {name} that step {from.intent + 1} adds
          </List.Title>
          <List.Description>
            Estimate, not in the text that you sign: about{" "}
            {unitsQuantity(BigInt(estimate.amount), token.decimals)} {name}
          </List.Description>
        </List.Content>
      </List.Item>
    );
  };

  return (
    <List.Root aria-label="Amounts from earlier steps" className="min-w-0">
      {chained.flatMap((inputs, position) => inputs.map((input) => row(input, position)))}
    </List.Root>
  );
}
