import { RiArrowDownLine } from "@remixicon/react";
import type { ReactNode } from "react";

import { CheckGlyph, SendGlyph, ServiceGlyph, SignGlyph } from "./Glyphs";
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
    Send 1 USDC to Coinbase
  </span>
);

const Sentence = () => (
  <span className="block rounded-item bg-emphasized px-xs py-2xs font-mono type-mono-xs text-strong">
    {SENTENCE}
  </span>
);

/// The whole idea, left to right: what someone wants, what they sign, and what the chain checks.
export function Flow() {
  return (
    <ol
      aria-label="How a transaction runs with intents"
      className="primer-flow grid grid-cols-1 gap-y-sm md:grid-cols-[1.25fr_auto_1.3fr_auto_1fr_auto_1fr_auto_1fr] md:gap-x-sm"
    >
      <Node picture={<Bubble />} label="What you want">
        <Term name="intent" meaning="what you want" />
      </Node>
      <Arrow />
      <Node picture={<ServiceGlyph />} label="A service translates it">
        <p className="type-body-xs text-subtle">
          It reads the onchain registry and returns Solana instructions and one sentence:
        </p>
        <Sentence />
        <p className="type-body-xs-strong text-warning">Not trusted. The chain checks it.</p>
        <Term name="registry" meaning="the catalogue it reads" />
        <Term name="implementation" meaning="how one protocol does it" />
      </Node>
      <Arrow />
      <Node picture={<SignGlyph />} label="signMessage the sentence">
        <p className="type-body-xs text-subtle">
          On a hardware or a software wallet, with Ed25519 or a quantum-safe key.
        </p>
      </Node>
      <Arrow />
      <Node picture={<SendGlyph />} label="Signature and instructions go to Solana">
        <p className="type-body-xs text-subtle">Anyone sends and pays the fee.</p>
      </Node>
      <Arrow />
      <Node
        picture={
          <span className="text-brand">
            <CheckGlyph />
          </span>
        }
        label="The onchain registry and text verifier check it"
      >
        <p className="type-body-xs text-subtle">
          The instructions match the sentence, and the owner signed it. Then the vault runs them.
        </p>
      </Node>
    </ol>
  );
}
