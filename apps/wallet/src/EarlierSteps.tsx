import type { ChainedInput } from "@intents/client/service";
import type { CommandContext } from "@intents/command/context";
import { Button } from "@solana/ui/button";
import { List } from "@solana/ui/list";
import { Spinner } from "@solana/ui/spinner";

import type { WalletState } from "@/data";
import type { EarlierStep } from "@/earlier-steps";
import type { ReadyPreview } from "@/Flow";
import { nameText, shownName } from "@/names";
import { shownToken, TokenMark, unitsQuantity } from "@/TokenMark";
import { TOUCH_BUTTON } from "@/touch";

/// What a step shows besides its words: a spinner while it plans, or the problems of a step that
/// failed, each with the step's number.
function StepState(props: { step: EarlierStep; number: number }) {
  const { step } = props;
  switch (step.kind) {
    case "planning":
      return <Spinner aria-label="Planning" className="ms-xs inline-block align-middle" />;
    case "planned":
      return null;
    case "failed":
      return step.problems.map((problem) => (
        <p key={problem} className="type-body-xs whitespace-pre-line text-danger">
          Step {props.number} · {problem}
        </p>
      ));
    default:
      return step satisfies never;
  }
}

/// The steps above the box. Only the last one can change, because a later step reads an earlier
/// one by its position.
export function EarlierSteps(props: {
  steps: readonly EarlierStep[];
  onEditLast: (() => void) | null;
}) {
  if (props.steps.length === 0) return null;

  return (
    <div className="flex flex-wrap items-center justify-between gap-sm max-sm:flex-nowrap max-sm:items-start">
      <ol aria-label="Earlier steps" className="flex min-w-0 flex-col gap-2xs type-body-sm">
        {props.steps.map((step, position) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: a step's position in the plan is its identity.
          <li key={position} className="wrap-anywhere" aria-busy={step.kind === "planning"}>
            <span className="text-subtle">Step {position + 1}</span> {step.text}
            <StepState step={step} number={position + 1} />
          </li>
        ))}
      </ol>
      {props.onEditLast !== null && (
        <Button variant="ghost" size="sm" className={TOUCH_BUTTON} onClick={props.onEditLast}>
          Edit step {props.steps.length}
        </Button>
      )}
    </div>
  );
}

/// The words of a chained input: what it reads, and the estimate with its mint, or the raw integer
/// of a field without an amount display.
interface ChainedWords {
  title: string;
  estimate: string;
}

/// Each value that a step reads from an earlier one. The reference is what the owner signs. The
/// estimate is the service's, and the text does not state it.
export function ChainedAmounts(props: {
  ready: ReadyPreview;
  context: CommandContext<WalletState>;
}) {
  const { wallet } = props.context;
  const { chained } = props.ready.planned.preview;
  const words = ({ from, measurement, estimate }: ChainedInput): ChainedWords => {
    const reference = `{step ${from.intent + 1} ${from.output}}`;
    if (estimate.mint === null) return { title: reference, estimate: estimate.amount };

    const token = shownToken(estimate.mint, wallet, [], props.ready.decimals);
    const name = nameText(shownName(estimate.mint, wallet));
    const quantity = `${unitsQuantity(BigInt(estimate.amount), token.decimals)} ${name}`;
    switch (measurement) {
      case "increase":
        return { title: `All ${name} that step ${from.intent + 1} adds`, estimate: quantity };
      case "field":
        return { title: reference, estimate: quantity };
      default:
        return measurement satisfies never;
    }
  };
  const row = (input: ChainedInput, position: number) => {
    const { estimate, spends } = input;
    const shown = words(input);

    return (
      <List.Item key={`${position}-${input.input}`}>
        {estimate.mint !== null && (
          <List.Media>
            <TokenMark
              token={shownToken(estimate.mint, wallet, [], props.ready.decimals)}
              size="md"
            />
          </List.Media>
        )}
        <List.Content>
          <List.Description>
            Step {position + 1} · {spends ? "You spend" : "Uses"}
          </List.Description>
          <List.Title className="type-body-lg-strong wrap-anywhere max-md:whitespace-normal">
            {shown.title}
          </List.Title>
          <List.Description className="max-md:whitespace-normal">
            Estimate, not in what you sign: about {shown.estimate}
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
