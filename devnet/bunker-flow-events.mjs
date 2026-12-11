// biome-ignore lint/style/noRestrictedImports: The standalone devnet checks share the base58 codec.
import { fromBase58 } from "../e2e/surfnet.mjs";
import { BUNKER_PROGRAM, discriminator } from "./bunker-accounts.mjs";

const EXECUTE = "execute";
const MONITORED = [
  EXECUTE,
  "propose_owner",
  "accept_owner",
  "cancel_owner_proposal",
  "set_config_authority",
];
const BUNKER_CALLS = new Map(
  MONITORED.map((name) => [discriminator(`global:${name}`).toString("hex"), name])
);

function bunkerCall(instruction) {
  if (instruction.programId !== BUNKER_PROGRAM) return undefined;
  if (
    typeof instruction.data !== "string" ||
    !/^[1-9A-HJ-NP-Za-km-z]{1,6000}$/.test(instruction.data)
  ) {
    throw new Error("Invalid Bunker instruction data");
  }

  const tag = fromBase58(instruction.data).subarray(0, 8).toString("hex");
  const name = BUNKER_CALLS.get(tag);
  if (name === undefined) return undefined;

  const [bunker, vault] = instruction.accounts;
  if (typeof bunker !== "string" || (name === EXECUTE && typeof vault !== "string")) {
    throw new Error("Missing Bunker instruction accounts");
  }

  return { name, bunker, vault };
}

function tokenHoldings(balances, vault) {
  if (!Array.isArray(balances)) throw new Error("Missing token balance metadata");

  const holdings = new Map();
  for (const balance of balances) {
    if (typeof balance.owner !== "string") throw new Error("Missing token balance owner");
    if (balance.owner !== vault) continue;

    const { mint, uiTokenAmount } = balance;
    if (typeof mint !== "string" || !/^[0-9]+$/.test(uiTokenAmount?.amount)) {
      throw new Error("Invalid token balance");
    }

    holdings.set(mint, (holdings.get(mint) ?? 0n) + BigInt(uiTokenAmount.amount));
  }

  return holdings;
}

function lamportsAt(balances, index) {
  const lamports = balances?.[index];
  if (!Number.isSafeInteger(lamports) || lamports < 0) throw new Error("Invalid lamport balance");

  return BigInt(lamports);
}

function outflows(vault, message, meta) {
  const index = message.accountKeys.findIndex(({ pubkey }) => pubkey === vault);
  const sol = lamportsAt(meta.preBalances, index) - lamportsAt(meta.postBalances, index);
  const before = tokenHoldings(meta.preTokenBalances, vault);
  const after = tokenHoldings(meta.postTokenBalances, vault);

  return [
    ...(sol > 0n ? [{ asset: "SOL", amount: sol.toString() }] : []),
    ...Array.from(before).flatMap(([asset, balance]) => {
      const debit = balance - (after.get(asset) ?? 0n);
      return debit > 0n ? [{ asset, amount: debit.toString() }] : [];
    }),
  ];
}

export function bunkerEvents(landed, signature) {
  const { meta, transaction, slot } = landed ?? {};
  if (
    !meta ||
    !("err" in meta) ||
    transaction?.signatures?.[0] !== signature ||
    !Number.isSafeInteger(slot)
  ) {
    throw new Error("Missing finalized transaction evidence");
  }

  if (meta.err !== null) return [];
  if (!Array.isArray(meta.innerInstructions)) throw new Error("Missing inner instruction metadata");

  const { message } = transaction;
  const calls = [
    ...message.instructions,
    ...meta.innerInstructions.flatMap(({ instructions }) => instructions),
  ]
    .map(bunkerCall)
    .filter((call) => call !== undefined);

  const ownerChanges = calls
    .filter(({ name }) => name !== EXECUTE)
    .map(({ name, bunker }) => ({
      kind: "bunker-owner-change",
      instruction: name,
      bunker,
      signature,
      slot,
    }));

  const executions = new Map(
    calls.filter(({ name }) => name === EXECUTE).map((call) => [call.vault, call])
  );
  const flows = Array.from(executions.values()).flatMap(({ bunker, vault }) =>
    outflows(vault, message, meta).map(({ asset, amount }) => ({
      kind: "bunker-outflow",
      bunker,
      vault,
      asset,
      amount,
      signature,
      slot,
    }))
  );

  return [...ownerChanges, ...flows];
}
