// The service calls of a typing walk, recorded from a live service or replayed from a fixture. A
// call is keyed by its request with sorted keys, so the same request always finds its answer. A
// replay refuses a request that the fixture does not hold, so a walk that changes its calls fails
// until the live mode records it again.

import type {
  BatchedAnswer,
  BatchedRead,
  Candidate,
  ImplementationDefinition,
  ReadsAnswer,
} from "@sdp/intents-client/service";

import type { IntentRequest } from "#/fill/prepare";
import { ReadBatch } from "#/fill/read-batch";
import type { CommandService, MatchesBody, NewKey } from "#/fill/service";

/// The answer of one call, or the message of the error that it threw.
export type Recorded = { answer: unknown } | { error: string };

export type TapeJson = Record<string, Recorded>;

/// What a walk asks outside the package, before `ReadBatch` batches its reads.
export interface RawService {
  matches: (interfaceId: string, version: string, body: MatchesBody) => Promise<Candidate[]>;
  read: (read: BatchedRead) => Promise<BatchedAnswer>;
  implementationDocument: (
    id: string,
    version: string
  ) => Promise<Pick<ImplementationDefinition, "reads" | "postConditions">>;
  mintDecimals: (mint: string) => Promise<number>;
  proposalRent: (multisig: string, transaction: IntentRequest) => Promise<string>;
}

function sortedKeys(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sortedKeys);
  if (typeof value !== "object" || value === null) return value;

  const entries = Object.entries(value).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return Object.fromEntries(entries.map(([key, inner]) => [key, sortedKeys(inner)]));
}

export const callKey = (route: string, request: unknown) =>
  `${route} ${JSON.stringify(sortedKeys(request))}`;

/// The fresh keys of a walk, the same on every run, so a recorded `matches` call finds its answer.
const NEW_KEY_ADDRESSES = [
  // biome-ignore lint/security/noSecrets: a fixed address with no key, for a walk's new accounts.
  "CSifu3kDAzyFX9iVh7SytZa9qLnT9YmKs1b46KsHhTC9",
  // biome-ignore lint/security/noSecrets: a fixed address with no key, for a walk's new accounts.
  "2iEfJCtSV2C7AdBwKEhBemP2tk2FMSnV31mqDZrztfKk",
  // biome-ignore lint/security/noSecrets: a fixed address with no key, for a walk's new accounts.
  "E9NsoyZA7Bkz57UpeRt8RvrzhLTjGfjRuZbCEx71x9G8",
];

/// New keys in a fixed order. A walk signs nothing, so `sign` refuses.
export function newKeys(): () => Promise<NewKey> {
  let next = 0;
  return () => {
    const address = NEW_KEY_ADDRESSES[next % NEW_KEY_ADDRESSES.length] ?? "";
    next += 1;
    return Promise.resolve({
      address,
      sign: () => Promise.reject(new Error("a typing walk signs nothing")),
    });
  };
}

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

/// Records each call of `live` into `tape`, and answers as `live` answers.
export function recording(live: RawService, tape: TapeJson): RawService {
  async function kept<T>(key: string, call: () => Promise<T>): Promise<T> {
    try {
      const answer = await call();
      tape[key] = { answer };
      return answer;
    } catch (error) {
      tape[key] = { error: errorText(error) };
      throw error;
    }
  }

  return {
    matches: (id, version, body) =>
      kept(callKey("matches", { id, version, body }), () => live.matches(id, version, body)),
    read: (read) => kept(callKey("read", read), () => live.read(read)),
    implementationDocument: (id, version) =>
      kept(callKey("document", { id, version }), () => live.implementationDocument(id, version)),
    mintDecimals: (mint) => kept(callKey("decimals", mint), () => live.mintDecimals(mint)),
    proposalRent: (multisig, transaction) =>
      kept(callKey("proposalRent", { multisig, transaction }), () =>
        live.proposalRent(multisig, transaction)
      ),
  };
}

/// Answers each call from `tape`. A call that the tape does not hold fails the walk.
export function replaying(tape: TapeJson): RawService {
  // The fixture's JSON holds each answer as the live call returned it.
  const answer = <T>(key: string): Promise<T> => {
    const found = tape[key];
    if (found === undefined)
      return Promise.reject(new Error(`no recorded answer for ${key}. Record it with --live`));
    if ("error" in found) return Promise.reject(new Error(found.error));

    return Promise.resolve(found.answer as T);
  };

  return {
    matches: (id, version, body) => answer(callKey("matches", { id, version, body })),
    read: (read) => answer(callKey("read", read)),
    implementationDocument: (id, version) => answer(callKey("document", { id, version })),
    mintDecimals: (mint) => answer(callKey("decimals", mint)),
    proposalRent: (multisig, transaction) =>
      answer(callKey("proposalRent", { multisig, transaction })),
  };
}

/// The command service over `raw`, with its reads in batches as the wallet sends them.
export function commandServiceOf(raw: RawService): CommandService {
  const reads = new ReadBatch({
    reads: async (batch: BatchedRead[]): Promise<ReadsAnswer> => ({
      reads: await Promise.all(batch.map((read) => raw.read(read))),
      rpcCalls: {},
    }),
  });

  return {
    matches: raw.matches,
    read: (read) => reads.read(read),
    implementationDocument: raw.implementationDocument,
    mintDecimals: raw.mintDecimals,
    proposalRent: raw.proposalRent,
    newKey: newKeys(),
  };
}
