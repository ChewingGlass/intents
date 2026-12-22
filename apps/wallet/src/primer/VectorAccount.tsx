import { RiArrowRightLine } from "@remixicon/react";

import { Section } from "./Section";
import { SENTENCE, Slip } from "./Slip";
import { Ticks } from "./Ticks";

const SIGNED_TEXT = `${SENTENCE}

Network: Devnet
Nonce: 0-FNrt…
Valid: until 05:28:33 UTC`;

const ADDRESS = "7xKX…sAsU";

/// What a Vector account adds to the flow above: a text verifier, a scope, a guard, its names and
/// its votes.
export function VectorAccount() {
  return (
    <Section
      id="vector"
      title="Bunker"
      lede="A smart wallet whose owner signs text, never a transaction. Its vault is a PDA."
    >
      <div className="grid grid-cols-1 gap-2xl md:grid-cols-2">
        <section aria-labelledby="verifier" className="flex flex-col gap-sm">
          <h3 id="verifier" className="type-body-lg-strong text-strong">
            Quantum safe
          </h3>
          <p className="flex flex-wrap items-center gap-xs font-mono type-mono-sm">
            <span className="text-muted">Ed25519</span>
            <RiArrowRightLine className="size-icon-sm text-muted" aria-hidden />
            <span className="rounded-item bg-brand-subtle px-xs py-3xs text-strong">ML-DSA-44</span>
          </p>
          <p className="type-body-sm text-subtle">
            The owner key can be post-quantum. Any ML-DSA-44 signer works. This wallet's passkey and
            24-word phrase are one way.
          </p>
        </section>
        <section aria-labelledby="once" className="flex flex-col gap-sm">
          <h3 id="once" className="type-body-lg-strong text-strong">
            Each text runs once
          </h3>
          <Slip text={SIGNED_TEXT} size="sm" />
          <p className="type-body-sm text-subtle">
            The nonce moves when the text runs. A text lives at most as long as the scope allows.
          </p>
        </section>
        <section aria-labelledby="labels" className="flex flex-col gap-sm">
          <h3 id="labels" className="type-body-lg-strong text-strong">
            Labels from your own book
          </h3>
          <p className="flex flex-wrap items-center gap-xs font-mono type-mono-sm">
            <span className="text-muted line-through">{ADDRESS}</span>
            <RiArrowRightLine className="size-icon-sm text-muted" aria-hidden />
            <span className="rounded-item bg-brand-subtle px-xs py-3xs text-strong">Coinbase</span>
          </p>
          <p className="type-body-sm text-subtle">
            A message prints labels only from the vault's own onchain book.
          </p>
        </section>
        <section aria-labelledby="squads" className="flex flex-col gap-sm">
          <h3 id="squads" className="type-body-lg-strong text-strong">
            Squads votes you can read
          </h3>
          <Slip
            text="approve Squads transaction 1 of Ops: transfer 1 SOL from treasury to Coinbase"
            size="sm"
          />
          <p className="type-body-sm text-subtle">
            <Ticks text="A bunker votes as a Squads member. The proposal stores the registry's `execute`, which checks the intent again when it runs." />
          </p>
        </section>
      </div>
    </Section>
  );
}
