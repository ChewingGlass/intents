import { RiAlertLine, RiArrowDownLine, RiArrowRightLine } from "@remixicon/react";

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

/// An address outside the signer's book, which the sentence prints in full.
const ATTACKER = noise(44, 66)
  .map((value) => BASE58[value % BASE58.length])
  .join("");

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
        Accounts and bytes. Nothing says that this hands over the admin key.
      </p>
    </figure>
  );
}

/// The same Squads vote as an intent: the sentence names who gets the admin key.
function IntentPanel() {
  return (
    <figure className="flex min-w-0 flex-col gap-sm">
      <figcaption className="type-label-md-strong text-brand">
        What the signer reads with intents
      </figcaption>
      <div className="flex flex-col justify-center gap-md md:h-64">
        <p className="signed-text rounded-item bg-emphasized px-lg py-md font-mono text-[clamp(1rem,1.8vw,1.25rem)] leading-[1.5] text-strong">
          approve Squads transaction 4 of Ops: update Drift admin to{" "}
          <span className="text-danger">{ATTACKER}</span>
        </p>
        <p className="flex items-start gap-xs type-body-sm text-strong">
          <RiAlertLine className="mt-px size-icon-sm shrink-0 text-danger" aria-hidden />
          The new admin is not in your book, so its address prints in full.
        </p>
      </div>
      <p className="type-body-sm text-subtle">
        One sentence. The signer sees who gets the admin key.
      </p>
    </figure>
  );
}

/// A wallet's view of one transaction today, beside the same transaction as an intent.
export function Compare() {
  return (
    <div className="grid grid-cols-1 items-center gap-md md:grid-cols-[1fr_auto_1fr] md:gap-lg">
      <TodayPanel />
      <RiArrowRightLine className="hidden size-icon-xl text-muted md:block" aria-hidden />
      <RiArrowDownLine className="mx-auto size-icon-xl text-muted md:hidden" aria-hidden />
      <IntentPanel />
    </div>
  );
}
