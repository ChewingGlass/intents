import { RiCloseLine } from "@remixicon/react";

import { Section } from "./Section";

type Tone = "check" | "built" | "tampered";

const TONE: Record<Tone, string> = {
  check: "border-brand bg-brand-subtle",
  built: "border-default bg-page",
  tampered: "border-danger bg-danger-subtle",
};

function Block(props: { name: string; tone: Tone }) {
  return (
    <div
      className={`flex min-h-control-xl items-center justify-center rounded-item border px-sm py-xs text-center font-mono type-mono-sm-strong text-strong ${TONE[props.tone]}`}
    >
      {props.name}
    </div>
  );
}

const NOTES = {
  begin:
    "Rebuilds the instructions from the registry and compares: bytes for a static recipe, a hash for a builder.",
  built: "The instructions, as sent.",
  end: "Checks each postcondition after the span.",
};

function Lane(props: { label: string; tampered: boolean }) {
  return (
    <div className="flex flex-col gap-xs">
      <p className="type-label-md-strong text-subtle">{props.label}</p>
      <div className="grid grid-cols-1 gap-xs sm:grid-cols-[1fr_2fr_1fr]">
        <Block name="execute: build" tone="check" />
        <Block
          name={props.tampered ? "built × N, changed: pays 9fQ3…" : "built × N"}
          tone={props.tampered ? "tampered" : "built"}
        />
        <Block name="execute: check" tone="check" />
      </div>
      {props.tampered ? (
        <p className="flex items-center gap-xs type-body-md-strong text-danger">
          <RiCloseLine className="size-icon-md shrink-0" aria-hidden />
          No match. The transaction fails, and nothing moves.
        </p>
      ) : (
        <div className="grid grid-cols-1 gap-xs type-body-sm text-subtle sm:grid-cols-[1fr_2fr_1fr]">
          <p>{NOTES.begin}</p>
          <p>{NOTES.built}</p>
          <p>{NOTES.end}</p>
        </div>
      )}
    </div>
  );
}

export function Transaction() {
  return (
    <Section
      id="transaction"
      title="The transaction proves its sentence"
      lede="The service builds the transaction, and the chain does not trust it. The onchain registry rebuilds the instructions and checks them."
    >
      <figure className="flex flex-col gap-2xl">
        <Lane label="What the service returned" tampered={false} />
        <Lane label="What a compromised service returns" tampered />
      </figure>
    </Section>
  );
}
