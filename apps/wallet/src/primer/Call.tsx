import { RiArrowDownLine, RiArrowRightLine } from "@remixicon/react";

import { Section } from "./Section";
import { SENTENCE, Slip } from "./Slip";

const REQUEST = `POST /v1/intents
{
  "kind": "plan",
  "cluster": "devnet",
  "payers": { "fee": "KoRa…" },
  "intents": [{
    "interface":
      "chewing.glass/token.transfer@^1",
    "implementation":
      "chewing.glass/splToken.transfer@^1",
    "inputs": {
      "from": "7xKX…",
      "to": "9aBc…",
      "mint": "EPjF…",
      "amount": "100000000"
    }
  }]
}`;

const ANSWER = `{
  "next": {
    "kind": "sign",
    "steps": [{
      "transaction": {
        "version": 1,
        "messageBytes": "AQAB…"
      },
      "message":`;
function Code({ text, label }: { text: string; label: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      <p className="type-label-sm-strong text-subtle">{label}</p>
      <pre className="overflow-x-auto rounded-item bg-sunken px-md py-sm font-mono type-mono-xs text-strong">
        {text}
      </pre>
    </div>
  );
}

export function Call() {
  return (
    <Section
      id="call"
      title="One call for any protocol"
      lede="The caller sends inputs, not accounts. The planner derives the ATAs, PDAs and transfer hook accounts from the recipe, and returns a transaction with the message that proves it."
    >
      <figure className="grid grid-cols-1 items-center gap-md md:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] md:gap-lg">
        <Code text={REQUEST} label="The request" />
        <RiArrowRightLine className="hidden size-icon-xl text-muted md:block" aria-hidden />
        <RiArrowDownLine className="mx-auto size-icon-xl text-muted md:hidden" aria-hidden />
        <div className="flex min-w-0 flex-col gap-xs">
          <Code text={ANSWER} label="The answer" />
          <Slip text={SENTENCE} size="md" />
          <p className="type-body-sm text-subtle">
            The signer's verifier renders the same message again from the transaction and the
            registry, never from the service.
          </p>
        </div>
      </figure>
    </Section>
  );
}
