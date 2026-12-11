import { createHash } from "node:crypto";

const ADDRESS = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/;
export const SIGNATURE = /^[1-9A-HJ-NP-Za-km-z]{64,88}$/;

const matches = (value, pattern) => typeof value === "string" && pattern.test(value);

export function readCanary(value) {
  if (
    !matches(value?.vault, ADDRESS) ||
    !matches(value.signature, SIGNATURE) ||
    (value.before !== undefined && !matches(value.before, SIGNATURE)) ||
    !matches(value.lamports, /^[1-9][0-9]*$/) ||
    !matches(value.messageSha256, /^[a-f0-9]{64}$/)
  ) {
    throw new Error("Invalid devnet canary fixture");
  }

  return value;
}

export async function checkCanary(service, canary, events) {
  const debit = events.find(
    ({ kind, asset, vault }) =>
      kind === "bunker-outflow" && asset === "SOL" && vault === canary.vault
  );

  if (debit?.amount !== canary.lamports) throw new Error("Canary ledger debit changed");

  const url = new URL(
    `${service.pathname.replace(/\/$/, "")}/v1/wallets/${canary.vault}/history`,
    service
  );
  url.searchParams.set("limit", "20");
  if (canary.before !== undefined) url.searchParams.set("before", canary.before);

  const response = await fetch(url, { redirect: "error", signal: AbortSignal.timeout(15_000) });
  if (!response.ok) throw new Error(`Canary history HTTP ${response.status}`);

  const { transactions } = await response.json();
  const history = transactions?.find(({ signature }) => signature === canary.signature);
  if (
    history?.status !== "succeeded" ||
    history.slot !== String(debit.slot) ||
    history.lamportsChange !== `-${debit.amount}` ||
    history.intents?.length !== 1 ||
    typeof history.intents[0].message !== "string"
  ) {
    throw new Error("Canary history differs from finalized ledger evidence");
  }

  const digest = createHash("sha256").update(history.intents[0].message).digest("hex");
  if (digest !== canary.messageSha256) throw new Error("Canary intent text changed");

  return { kind: "bunker-canary", signature: canary.signature, slot: debit.slot };
}
