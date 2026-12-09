import { RiCheckLine, RiCloseLine } from "@remixicon/react";

import { Section } from "./Section";
import { Ticks } from "./Ticks";

type Tone = "check" | "built" | "tampered";

const TONE: Record<Tone, string> = {
  check: "border-brand bg-brand-subtle",
  built: "border-default bg-page",
  tampered: "border-danger bg-danger-subtle",
};

function Block(props: { name: string; tone: Tone; wide?: boolean }) {
  return (
    <div
      className={`flex min-h-control-xl items-center justify-center rounded-item border px-sm py-xs text-center font-mono type-mono-sm-strong text-strong ${TONE[props.tone]} ${props.wide === true ? "sm:flex-[2]" : "sm:flex-1"}`}
    >
      {props.name}
    </div>
  );
}

const STEPS = [
  {
    name: "begin_intent",
    does: "Reads the registry accounts and rebuilds the instructions. A static recipe compares byte for byte. A builder runs by CPI in hashed mode, and the hashes must match. It then writes the guards.",
  },
  {
    name: "built × N",
    does: "The implementation's instructions, as the plan built them. A wallet or a relay can send them.",
  },
  {
    name: "end_intent",
    does: "Evaluates the guards: each postcondition, against the accounts after the span.",
  },
];

function Lane(props: { label: string; tampered: boolean }) {
  return (
    <div className="flex flex-col gap-xs">
      <p className="type-label-md-strong text-subtle">{props.label}</p>
      <div className="flex flex-col gap-xs sm:flex-row">
        <Block name="begin_intent" tone="check" />
        <Block
          name={props.tampered ? "built × N, changed: pays 9fQ3…" : "built × N"}
          tone={props.tampered ? "tampered" : "built"}
          wide
        />
        <Block name="end_intent" tone="check" />
      </div>
      {props.tampered ? (
        <p className="flex items-center gap-xs type-body-md-strong text-danger">
          <RiCloseLine className="size-icon-md shrink-0" aria-hidden />
          The rebuild does not match the span. The transaction fails, and nothing moves.
        </p>
      ) : (
        <p className="flex items-center gap-xs type-body-md-strong text-success">
          <RiCheckLine className="size-icon-md shrink-0" aria-hidden />
          The instructions match, and the postconditions hold.
        </p>
      )}
    </div>
  );
}

export function Transaction() {
  return (
    <Section
      id="transaction"
      title="The transaction proves its message"
      lede="Each intent is one span of the transaction. A compromised service can change the instructions it returns, and the chain refuses them."
    >
      <figure className="flex flex-col gap-2xl">
        <Lane label="What the service returned" tampered={false} />
        <dl className="grid grid-cols-1 gap-md sm:grid-cols-[1fr_2fr_1fr]">
          {STEPS.map((step) => (
            <div key={step.name} className="flex flex-col gap-3xs">
              <dt className="font-mono type-mono-sm-strong text-strong">{step.name}</dt>
              <dd className="type-body-sm text-subtle">
                <Ticks text={step.does} />
              </dd>
            </div>
          ))}
        </dl>
        <Lane label="What a compromised service returns" tampered />
      </figure>
    </Section>
  );
}
