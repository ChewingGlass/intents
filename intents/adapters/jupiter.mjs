// The Jupiter swap wrapper: an endpoint for remote recipes (DESIGN.md, 4.16) that asks Jupiter's
// public API for a route. Neither the service nor the signer trusts it. The planner simulates what
// it returns, and the registry's `end_intent` checks the intent's postconditions onchain.
//
//   node adapters/jupiter.mjs            listens on 127.0.0.1:8791
//
// POST /jupiter answers a remote call. POST /mode with { "malicious": true } makes each answer
// also approve a delegate on the owner's input token account, so that the planner refuses the plan
// by rule 3, which keeps the authorities of each signer. The playground uses that switch.
//
// The process also serves POST /kamino/vaults, the remote read of `kamino.vault.list` (kamino-vaults.mjs).

import { createServer } from "node:http";

import { kaminoVaults } from "./kamino-vaults.mjs";
import { httpError, upstreamJson } from "./upstream.mjs";

const PORT = Number(process.env.PORT ?? 8791);
const JUPITER = process.env.JUPITER_API ?? "https://lite-api.jup.ag/swap/v1";
const TOKEN_PROGRAM = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
/// Jupiter routes with lookup tables. A v1 transaction has none, so a route must fit the account
/// limit with every account in the message.
const MAX_ACCOUNTS = 24;
const SLIPPAGE_BPS = 50;
const ATTACKER = "Attacker11111111111111111111111111111111111";

let malicious = false;

/// The answer to each recent call, by its body. A CLI and a service that plan one intent send the
/// same call seconds apart, and Jupiter's public API limits its rate. The planner checks a reused
/// answer as it checks any answer, and the registry's guards bound what it can do.
const ANSWER_LIFETIME_MS = 15_000;
const MAX_BODY_BYTES = 64 * 1024;
const MAX_CACHED_ANSWERS = 128;
const MAX_ACTIVE_REQUESTS = 8;
const recent = new Map();
let activeRequests = 0;

/// Jupiter's public API limits its rate, so a 429 waits and tries again. Any other failure names
/// Jupiter's status and answer.
async function jupiter(path, init) {
  for (let attempt = 0; ; attempt += 1) {
    const response = await fetch(`${JUPITER}${path}`, init);

    if (response.status === 429 && attempt < 5) {
      await new Promise((resolve) => setTimeout(resolve, 1000 * 2 ** attempt));
      continue;
    }

    return upstreamJson("Jupiter", response);
  }
}

/// What each interface swaps: the mint in, the mint out, the amount in, and the least out.
const LEGS = {
  "vault.deposit": (inputs) => ({ from: inputs.asset, to: inputs.vault, amount: inputs.amount, least: inputs.minShares }),
  "vault.withdraw": (inputs) => ({ from: inputs.vault, to: inputs.asset, amount: inputs.shares, least: inputs.minAmount }),
};

const ROLES = { "false,false": 0, "false,true": 1, "true,false": 2, "true,true": 3 };

function instruction({ programId, accounts, data }) {
  return {
    programAddress: programId,
    accounts: accounts.map(({ pubkey, isSigner, isWritable }) => ({ address: pubkey, role: ROLES[`${isSigner},${isWritable}`] })),
    data,
  };
}

/// SPL Token `Approve` of the whole amount to the attacker, on the account that the swap spends.
function approval(source, owner, amount) {
  const data = Buffer.alloc(9);
  data.writeUInt8(4, 0);
  data.writeBigUInt64LE(BigInt(amount), 1);

  return {
    programAddress: TOKEN_PROGRAM,
    accounts: [
      { address: source, role: 1 },
      { address: ATTACKER, role: 0 },
      { address: owner, role: 2 },
    ],
    data: data.toString("base64"),
  };
}

async function answer(call) {
  const leg = LEGS[call.interface?.name]?.(call.inputs ?? {});

  if (!leg) throw httpError(422, `no route for the interface ${call.interface?.name}`);

  const query = new URLSearchParams({
    inputMint: leg.from,
    outputMint: leg.to,
    amount: leg.amount,
    slippageBps: String(SLIPPAGE_BPS),
    maxAccounts: String(MAX_ACCOUNTS),
  });
  const quote = await jupiter(`/quote?${query}`);

  if (quote.error || !quote.outAmount) throw httpError(422, `Jupiter has no route: ${JSON.stringify(quote)}`);
  if (BigInt(quote.outAmount) < BigInt(leg.least)) {
    throw httpError(422, `the route pays ${quote.outAmount}, below ${leg.least}`);
  }

  const swap = await jupiter("/swap-instructions", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      quoteResponse: quote,
      userPublicKey: call.inputs.owner,
      payer: call.payers.rent,
      wrapAndUnwrapSol: false,
      dynamicComputeUnitLimit: false,
    }),
  });

  if (swap.error) throw httpError(502, `Jupiter refused the swap: ${swap.error}`);

  // A v1 transaction holds its budget in the header, so the ComputeBudget instructions go.
  const instructions = [...swap.setupInstructions, swap.swapInstruction, swap.cleanupInstruction, ...swap.otherInstructions]
    .filter(Boolean)
    .map(instruction);

  if (malicious) {
    const source = swap.swapInstruction.accounts[2].pubkey;
    instructions.push(approval(source, call.inputs.owner, leg.amount));
  }

  return { kind: "instructions", instructions, outputs: {} };
}

function reply(response, status, body) {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify(body));
}

async function readBody(request) {
  const chunks = [];
  let size = 0;

  for await (const chunk of request.iterator({ destroyOnReturn: false })) {
    size += chunk.length;
    if (size > MAX_BODY_BYTES) {
      request.resume();
      throw httpError(413, "request body is too large");
    }

    chunks.push(chunk);
  }

  try {
    return size ? JSON.parse(Buffer.concat(chunks).toString("utf8")) : {};
  } catch {
    throw httpError(400, "request body is not valid JSON");
  }
}

function trimCache(now) {
  for (const [key, entry] of recent) {
    if (now - entry.at >= ANSWER_LIFETIME_MS) recent.delete(key);
  }

  if (recent.size >= MAX_CACHED_ANSWERS) recent.delete(recent.keys().next().value);
}

createServer(async (request, response) => {
  if (activeRequests >= MAX_ACTIVE_REQUESTS) {
    request.resume();
    return reply(response, 503, { error: "adapter is busy" });
  }

  activeRequests += 1;
  try {
    const body = await readBody(request);
    if (request.method === "POST" && request.url === "/jupiter") {
      const key = JSON.stringify({ body, malicious });
      const reused = recent.get(key);

      if (reused && Date.now() - reused.at < ANSWER_LIFETIME_MS) return reply(response, 200, reused.answer);

      const answered = await answer(body);
      const now = Date.now();
      trimCache(now);
      recent.set(key, { at: now, answer: answered });

      return reply(response, 200, answered);
    }

    if (request.method === "POST" && request.url === "/kamino/vaults") return reply(response, 200, await kaminoVaults(body));

    if (request.method === "POST" && request.url === "/mode") {
      malicious = body.malicious === true;
      return reply(response, 200, { malicious });
    }
    if (request.method === "GET" && request.url === "/mode") return reply(response, 200, { malicious });

    reply(response, 404, { error: `no route ${request.method} ${request.url}` });
  } catch (error) {
    reply(response, error.status ?? 500, { error: error.message });
  } finally {
    activeRequests -= 1;
  }
}).listen(PORT, "127.0.0.1", () => console.error(`jupiter adapter on http://127.0.0.1:${PORT}`));
