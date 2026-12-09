import {
  RiArrowDownLine,
  RiArrowRightLine,
  RiCheckLine,
  RiShieldCheckLine,
} from "@remixicon/react";

import { SENTENCE, Slip } from "./Slip";

// biome-ignore lint/security/noSecrets: the base58 alphabet.
const BASE58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// A fixed stream of pseudo-random numbers, so the picture is the same on every load.
function noise(count: number, seed: number): number[] {
  return Array.from({ length: count }).reduce<{ state: number; values: number[] }>(
    (acc) => {
      const state = (Math.imul(acc.state, 1103515245) + 12345) >>> 0;
      return { state, values: [...acc.values, state >>> 16] };
    },
    { state: seed, values: [] }
  ).values;
}

const ACCOUNTS = Array.from({ length: 5 }, (_, index) =>
  noise(44, index + 7)
    .map((value) => BASE58[value % BASE58.length])
    .join("")
);

const POSTCONDITIONS = [
  "At most 100 USDC leaves Vault 0",
  "No other token leaves Vault 0",
  "At least 100 USDC arrives at Bob",
];

const BYTES = noise(260, 2025)
  .map((value) => (value % 256).toString(16).padStart(2, "0"))
  .join(" ");

/// What a wallet shows for a transaction today: its accounts and its raw bytes.
function TodayPanel() {
  return (
    <figure className="flex min-w-0 flex-col gap-sm">
      <figcaption className="type-label-md-strong text-subtle">
        What a signer approves today
      </figcaption>
      <div
        aria-hidden
        className="primer-bytes h-56 overflow-hidden rounded-item border border-default p-md font-mono text-[11px] leading-[1.55] text-muted md:h-64"
      >
        {ACCOUNTS.map((account, index) => (
          <p key={account} className="truncate">
            #{index + 1} {account}
          </p>
        ))}
        <p className="mt-xs break-all">{BYTES}</p>
      </div>
      <p className="type-body-sm text-subtle">
        A message blob, or a simulation of it. Nothing checked says what lands.
      </p>
    </figure>
  );
}

/// The same transaction as an intent: one sentence, and what the chain checks about it.
function IntentPanel() {
  return (
    <figure className="primer-reveal flex min-w-0 flex-col gap-sm">
      <figcaption className="type-label-md-strong text-brand">
        What the signer reads with intents
      </figcaption>
      <div className="flex h-auto flex-col justify-center gap-md rounded-item border border-brand p-md md:h-64">
        <Slip text={SENTENCE} size="lg" />
        <ul className="flex flex-col gap-2xs">
          {POSTCONDITIONS.map((check) => (
            <li key={check} className="flex items-center gap-xs type-body-sm text-strong">
              <RiCheckLine className="size-icon-sm shrink-0 text-success" aria-hidden />
              {check}
            </li>
          ))}
        </ul>
        <p className="flex items-center gap-2xs type-label-sm-strong text-brand">
          <RiShieldCheckLine className="size-icon-sm" aria-hidden />
          Proved in the same transaction
        </p>
      </div>
      <p className="type-body-sm text-subtle">
        One message. The chain rebuilds the instructions and asserts the postconditions.
      </p>
    </figure>
  );
}

export function Hero() {
  return (
    <section aria-label="What intents are" className="flex flex-col gap-3xl">
      <div className="flex max-w-(--container-sm) flex-col gap-lg">
        <h1 className="type-display-lg text-strong">Read what you sign</h1>
        <p className="type-body-xl text-subtle">
          An intent names an interface, an implementation and its inputs. The registry turns it into
          instructions and one message that a person can read. The transaction then proves onchain
          that its instructions are the ones the message describes. Bunker is a smart wallet whose
          owner signs only that message.
        </p>
      </div>
      <div className="grid grid-cols-1 items-center gap-md md:grid-cols-[1fr_auto_1fr] md:gap-lg">
        <TodayPanel />
        <RiArrowRightLine className="hidden size-icon-xl text-muted md:block" aria-hidden />
        <RiArrowDownLine className="mx-auto size-icon-xl text-muted md:hidden" aria-hidden />
        <IntentPanel />
      </div>
    </section>
  );
}
