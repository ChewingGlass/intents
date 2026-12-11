// What preparing a command asks outside the package. The caller builds it over
// `@sdp/intents-client`, so the package sends no request and keeps no cache of its own.

import type { BatchedRead, Candidate, ImplementationDefinition } from "@sdp/intents-client/service";
import type { ApprovedRelayTransaction } from "@sdp/intents-verifier";

import type { IntentRequest } from "./prepare";
import type { AnsweredRead } from "./read-batch";

/// The body of a `matches` call.
export interface MatchesBody {
  inputs: Record<string, unknown>;
  payers: { fee: string };
}

/// A key for a new account that must sign its own creation, such as a coin's mint.
export interface NewKey {
  address: string;
  sign: (transaction: ApprovedRelayTransaction) => Promise<Uint8Array>;
}

export interface CommandService {
  matches: (interfaceId: string, version: string, body: MatchesBody) => Promise<Candidate[]>;
  /// One read of `POST /v1/reads`. The reads that a caller starts in one task must go in one
  /// batch, as `ReadBatch` sends them.
  read: (read: BatchedRead) => Promise<AnsweredRead>;
  /// The published document of an implementation version. Its read bindings, its own inputs and
  /// its postconditions are read.
  implementationDocument: (
    id: string,
    version: string
  ) => Promise<Pick<ImplementationDefinition, "reads" | "inputs" | "postConditions">>;
  newKey: () => Promise<NewKey>;
  mintDecimals: (mint: string) => Promise<number>;
  /// Converts amounts whose mint comes from the chosen implementation's on-chain recipe.
  resolveIntentAmounts?: (intent: IntentRequest, payer: string) => Promise<IntentRequest["inputs"]>;
  /// The lamports that `transaction` spends on rent when the vault of `multisig` runs it, which a
  /// proposal of it states as its rent cap.
  proposalRent: (multisig: string, transaction: IntentRequest) => Promise<string>;
}
