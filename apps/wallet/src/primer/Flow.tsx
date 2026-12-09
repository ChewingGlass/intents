import { RiArrowDownLine } from "@remixicon/react";
import type { ReactNode } from "react";

import { CheckGlyph, InstructionsGlyph, RegistryGlyph, RunGlyph, SignGlyph } from "./Glyphs";
import { SENTENCE } from "./Slip";

/// One word that the deeper sections use, set under the node that it names.
function Term({ name, meaning }: { name: string; meaning: string }) {
  return (
    <p className="type-body-xs text-subtle">
      <span className="font-mono text-strong">{name}</span> {meaning}
    </p>
  );
}

function Node(props: { picture: ReactNode; label: string; children?: ReactNode }) {
  return (
    <li className="flex min-w-0 items-start gap-md md:flex-col md:gap-sm">
      <div className="flex min-h-14 shrink-0 items-center text-strong">{props.picture}</div>
      <div className="flex min-w-0 flex-col gap-3xs">
        <p className="type-body-md-strong text-strong">{props.label}</p>
        {props.children}
      </div>
    </li>
  );
}

const Arrow = () => (
  <li aria-hidden className="flex justify-start ps-3 text-muted md:items-center md:ps-0 md:pt-3">
    <RiArrowDownLine className="size-icon-md md:-rotate-90" />
  </li>
);

const Bubble = () => (
  <span className="primer-bubble whitespace-nowrap rounded-md bg-brand px-sm py-xs type-body-md-strong text-on-brand">
    Send 1 USDC to Bob
  </span>
);

const Sentence = () => (
  <span className="block rounded-item bg-emphasized px-xs py-2xs font-mono type-mono-xs text-strong">
    {SENTENCE}
  </span>
);

/// The whole idea, left to right: what someone wants, how the chain proves it, and when it runs.
export function Flow() {
  return (
    <ol
      aria-label="How a transaction runs with intents"
      className="primer-flow grid grid-cols-1 gap-y-sm md:grid-cols-[1.1fr_auto_1fr_auto_1.2fr_auto_1fr_auto_1fr_auto_1fr] md:gap-x-sm"
    >
      <Node picture={<Bubble />} label="What you want">
        <Term name="intent" meaning="what you want" />
      </Node>
      <Arrow />
      <Node picture={<RegistryGlyph />} label="The registry translates it">
        <Term name="registry" meaning="the translator" />
        <Term name="implementation" meaning="how one protocol does it" />
      </Node>
      <Arrow />
      <Node picture={<InstructionsGlyph />} label="The exact instructions">
        <p className="type-body-xs text-subtle">and one sentence to read:</p>
        <Sentence />
      </Node>
      <Arrow />
      <Node picture={<SignGlyph />} label="You sign the sentence">
        <Term name="Bunker" meaning="signs only sentences" />
      </Node>
      <Arrow />
      <Node
        picture={
          <span className="text-brand">
            <CheckGlyph />
          </span>
        }
        label="The chain checks they match"
      >
        <Term name="begin_intent" meaning="rebuilds and compares" />
      </Node>
      <Arrow />
      <Node
        picture={
          <span className="text-brand">
            <RunGlyph />
          </span>
        }
        label="Only then it runs"
      >
        <Term name="end_intent" meaning="checks the result" />
      </Node>
    </ol>
  );
}
