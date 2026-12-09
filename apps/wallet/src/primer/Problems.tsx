import {
  type RemixiconComponentType,
  RiCheckLine,
  RiCloseLine,
  RiDoorClosedLine,
  RiEyeOffLine,
  RiServerLine,
  RiStackLine,
  RiTimerLine,
  RiToolsLine,
} from "@remixicon/react";

import { Section } from "./Section";
import { Ticks } from "./Ticks";

type Problem = { icon: RemixiconComponentType; title: string; today: string; fix: string };

const PROBLEMS: readonly Problem[] = [
  {
    icon: RiStackLine,
    title: "An SDK per protocol",
    today: "Each app ships an SDK for every protocol, and a protocol upgrade breaks every app.",
    fix: "The protocol owns its builder onchain and upgrades it with its program. One planner reads them all.",
  },
  {
    icon: RiToolsLine,
    title: "Instructions built and checked by hand",
    today:
      "Each client derives the accounts, ATAs, PDAs and transfer hook accounts, then checks them again.",
    fix: "The implementation's recipe derives them. The client sends inputs and gets a transaction.",
  },
  {
    icon: RiEyeOffLine,
    title: "Blind signing of byte blobs",
    today: "An approver sees accounts and bytes. Nothing checked says what the transaction does.",
    fix: "The signer reads one message, and the transaction proves it.",
  },
  {
    icon: RiTimerLine,
    title: "Simulation does not match what lands",
    today: "The simulation shows one state. The transaction can do something else when it lands.",
    fix: "`end_intent` asserts the postconditions onchain, in the same transaction. A state change between plan and landing fails it.",
  },
  {
    icon: RiServerLine,
    title: "A compromised backend can return anything",
    today: "The client signs whatever the service builds.",
    fix: "`begin_intent` rebuilds the instructions from the registry. A lying service gets nothing.",
  },
  {
    icon: RiDoorClosedLine,
    title: "One team gates every integration",
    today: "A central team adds each protocol, and agents cannot discover what exists.",
    fix: "Anyone publishes an implementation. The registry lists each one with typed inputs.",
  },
];

function ProblemRow({ problem }: { problem: Problem }) {
  const Icon = problem.icon;
  return (
    <li className="grid grid-cols-[auto_1fr] gap-x-md gap-y-xs border-separator border-t py-lg md:grid-cols-[auto_1.1fr_1fr_1fr] md:gap-x-xl">
      <span className="row-span-3 flex size-control-lg items-center justify-center rounded-full bg-emphasized text-strong md:row-span-1">
        <Icon className="size-icon-md" aria-hidden />
      </span>
      <h3 className="type-body-lg-strong text-strong md:pt-2xs">{problem.title}</h3>
      <p className="flex gap-xs type-body-sm text-subtle md:pt-2xs">
        <RiCloseLine className="mt-px size-icon-sm shrink-0 text-danger" aria-label="Today:" />
        {problem.today}
      </p>
      <p className="flex gap-xs type-body-sm text-strong md:pt-2xs">
        <RiCheckLine
          className="mt-px size-icon-sm shrink-0 text-success"
          aria-label="With intents:"
        />
        <span>
          <Ticks text={problem.fix} />
        </span>
      </p>
    </li>
  );
}

export function Problems() {
  return (
    <Section
      id="problems"
      title="What is broken today, and the fix"
      lede="In the Drift exploit, signers approved admin transactions whose effect they could not read. Clear signing would have prevented it."
    >
      <div>
        <div
          aria-hidden
          className="hidden grid-cols-[auto_1.1fr_1fr_1fr] gap-x-xl pb-xs type-label-sm-strong text-subtle md:grid"
        >
          <span className="w-(--size-control-lg)" />
          <span>The problem</span>
          <span>Today</span>
          <span className="text-brand">With intents</span>
        </div>
        <ul>
          {PROBLEMS.map((problem) => (
            <ProblemRow key={problem.title} problem={problem} />
          ))}
        </ul>
      </div>
    </Section>
  );
}
