import { RiArrowRightLine } from "@remixicon/react";

import { Section } from "./Section";
import { SENTENCE, Slip } from "./Slip";
import { Ticks } from "./Ticks";

const SIGNED_TEXT = `${SENTENCE}

Network: Devnet
Nonce: 0-FNrt…
Valid: 2026-12-09 05:26:33 to 05:31:22 UTC`;

const EXECUTE = [
  {
    title: "The owner signs the text",
    detail:
      "With Ed25519, or with ML-DSA-44 from a passkey or a 24-word phrase. A Ledger shows the text it signs.",
  },
  {
    title: "Anyone sends `bunker.execute`",
    detail:
      "The invocation, the nonce and the signature. The sender pays the fee and needs no trust.",
  },
  {
    title: "The registry renders the text onchain",
    detail:
      "The bunker calls `begin_inner_intent` by CPI. It checks the recipe and writes the message into a scratch account.",
  },
  {
    title: "The bunker verifies the signature",
    detail:
      "Over that text, its nonce and its validity window. The nonce then moves, so the text runs once.",
  },
  {
    title: "The vault PDA runs exactly those instructions",
    detail: "Then `end_intent` checks the guards.",
  },
];

function ExecuteSteps() {
  return (
    <ol className="primer-steps flex flex-col gap-lg">
      {EXECUTE.map((step, index) => (
        <li key={step.title} className="relative grid grid-cols-[auto_1fr] gap-x-md">
          <span className="relative z-10 flex size-control-sm items-center justify-center rounded-full bg-brand type-label-sm-strong text-on-brand">
            {index + 1}
          </span>
          <div className="flex flex-col gap-3xs pt-3xs">
            <h3 className="type-body-md-strong text-strong">
              <Ticks text={step.title} />
            </h3>
            <p className="type-body-sm text-subtle">
              <Ticks text={step.detail} />
            </p>
          </div>
        </li>
      ))}
    </ol>
  );
}

export function Bunker() {
  return (
    <Section
      id="bunker"
      title="Bunker: a wallet that signs only text"
      lede="A bunker is a smart wallet with one owner key. Its vault is a PDA. The owner never signs a transaction, only the text."
    >
      <figure className="grid grid-cols-1 items-start gap-2xl md:grid-cols-[1fr_1.2fr]">
        <div className="flex flex-col gap-xs md:sticky md:top-2xl">
          <p className="type-label-md-strong text-subtle">What the owner signs</p>
          <Slip text={SIGNED_TEXT} size="md" />
        </div>
        <ExecuteSteps />
      </figure>
    </Section>
  );
}

const ADDRESS = "7xKX…sAsU";

/// The parts of a bunker that a signer notices: names, votes, and the controls of this release.
export function BunkerDetails() {
  return (
    <div className="grid grid-cols-1 gap-2xl md:grid-cols-3">
      <section aria-labelledby="labels" className="flex flex-col gap-sm">
        <h3 id="labels" className="type-body-lg-strong text-strong">
          Labels from your own book
        </h3>
        <p className="flex flex-wrap items-center gap-xs font-mono type-mono-sm">
          <span className="text-muted line-through">{ADDRESS}</span>
          <RiArrowRightLine className="size-icon-sm text-muted" aria-hidden />
          <span className="rounded-item bg-brand-subtle px-xs py-3xs text-strong">Bob</span>
        </p>
        <p className="type-body-sm text-subtle">
          The owner's book names addresses onchain. A message prints only labels from the signer's
          own book, so an attacker cannot plant a look-alike name.
        </p>
      </section>
      <section aria-labelledby="squads" className="flex flex-col gap-sm">
        <h3 id="squads" className="type-body-lg-strong text-strong">
          Squads votes you can read
        </h3>
        <Slip
          text="approve Squads transaction 1 of Ops: transfer 1 SOL from treasury to Bob"
          size="sm"
        />
        <p className="type-body-sm text-subtle">
          <Ticks text="A bunker can be a Squads member. Its vote reads the stored transaction, and a stored `verify_intent_v1` check runs again whenever Squads executes it." />
        </p>
      </section>
      <section aria-labelledby="controls" className="flex flex-col gap-sm">
        <h3 id="controls" className="type-body-lg-strong text-strong">
          New in this release
        </h3>
        <ul className="flex flex-col gap-xs type-body-sm text-subtle">
          <li>The owner key rotates. The bunker's address no longer comes from the key.</li>
          <li>One bunker holds several vaults: Vault 0, Vault 1.</li>
          <li>A scope limits which intents the bunker may run.</li>
          <li>The owner key can be post-quantum: ML-DSA-44.</li>
        </ul>
      </section>
    </div>
  );
}
