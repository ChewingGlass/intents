// The read interfaces that the page runs through the service, found by name in what the registry
// offers. The reads that the page starts in one task go in one `POST /v1/reads`. A read that names no
// implementation takes the one approved implementation whose `applies` checks hold, which the service
// chooses in the same batch.

import {
  type BatchedAnswer,
  type BatchedRead,
  type InterfaceDefinition,
  ServiceError,
} from "@sdp/intents-client/service";
import { z } from "zod";

import { service } from "@/devnet/config";
import { DevnetError, fail } from "@/devnet/errors";
import { serviceCall } from "@/devnet/service-call";
import { caretRange } from "@/model/actions";
import type { Offered, OfferedImplementation } from "@/model/offered";

export interface OfferedRead {
  definition: InterfaceDefinition;
  implementations: readonly OfferedImplementation[];
}

export type ReadOutputs = Record<string, unknown>;

/// The offered read interface named `name`, such as `multisig.state`, from any chosen organization.
export function offeredRead(offered: Offered | null, name: string): OfferedRead | null {
  const definition = [...(offered?.definitions.values() ?? [])].find(
    (entry) => entry.read === true && entry.id.split("/")[1] === name
  );
  const implementations =
    definition === undefined ? [] : (offered?.implementations.get(definition.id) ?? []);

  return definition === undefined || implementations.length === 0
    ? null
    : { definition, implementations };
}

/// The offered read that lists entries of label kind `kind`: its array output states the kind, such as
/// `stake.list`'s `accounts` for `stake.account`.
export function listRead(offered: Offered | null, kind: string): OfferedRead | null {
  const definition = [...(offered?.definitions.values() ?? [])].find(
    (entry) =>
      entry.read === true &&
      entry.outputs.some((output) => output.labelKind === kind && typeof output.type === "object")
  );
  const implementations =
    definition === undefined ? [] : (offered?.implementations.get(definition.id) ?? []);

  return definition === undefined || implementations.length === 0
    ? null
    : { definition, implementations };
}

/// The answer of a read without a named implementation: the outputs, and the implementation that
/// the service chose, as a caret range such as `chewing.glass/token2022.metadata@^1`.
export interface AppliedRead {
  outputs: ReadOutputs;
  implementation: string;
}

/// A read waiting for its batch, and how its caller hears the answer.
interface Queued {
  read: BatchedRead;
  settle: (answer: BatchedAnswer | Error) => void;
}

/// The service takes at most this many reads in one batch.
const MAX_BATCH_READS = 100;

let queued: Queued[] = [];

/// Every read that the page starts in one task goes to the service in one `POST /v1/reads`.
function batched(read: BatchedRead): Promise<BatchedAnswer> {
  if (queued.length === 0) setTimeout(sendQueued, 0);

  return new Promise((resolve, reject) => {
    queued.push({
      read,
      settle: (answer) => (answer instanceof Error ? reject(answer) : resolve(answer)),
    });
  });
}

function sendQueued() {
  const sent = queued;
  queued = [];

  for (let at = 0; at < sent.length; at += MAX_BATCH_READS) {
    void sendBatch(sent.slice(at, at + MAX_BATCH_READS));
  }
}

async function sendBatch(batch: Queued[]) {
  try {
    const answer = await service.reads(batch.map((entry) => entry.read));
    for (const [index, entry] of batch.entries())
      entry.settle(answer.reads[index] ?? missingAnswer());
  } catch (error) {
    for (const entry of batch) entry.settle(asError(error));
  }
}

const missingAnswer = () => new Error("the service answered fewer reads than it was sent");
const asError = (error: unknown) => (error instanceof Error ? error : new Error(String(error)));

/// The outputs of one read in a batch. A read's own error fails as a service call fails.
export async function batchedRead(read: BatchedRead): Promise<AnsweredRead> {
  return serviceCall(async () => {
    const answer = await batched(read);
    if ("error" in answer)
      throw new ServiceError(0, answer.error.code, answer.error.message, answer.error.details);

    return answer;
  });
}

type AnsweredRead = Exclude<BatchedAnswer, { error: unknown }>;

/// The outputs of `read` for `inputs`, by the one approved implementation whose `applies` checks
/// hold, which the service chooses. `null` when none applies.
export async function readApplying(
  read: OfferedRead,
  inputs: ReadOutputs
): Promise<AppliedRead | null> {
  const { id, version } = read.definition;

  try {
    const answer = await batchedRead({ interface: caretRange(id, version), inputs });
    const [chosenId = "", chosenVersion = ""] = answer.implementation.split("@");
    return { outputs: answer.outputs, implementation: caretRange(chosenId, chosenVersion) };
  } catch (error) {
    if (
      error instanceof DevnetError &&
      error.failure.kind === "service" &&
      error.failure.code === "noImplementation"
    )
      return null;

    throw error;
  }
}

/// The outputs of `read` for `inputs`, by the implementation that applies. None is a failure.
export async function readAny(read: OfferedRead, inputs: ReadOutputs): Promise<ReadOutputs> {
  return (
    (await readApplying(read, inputs))?.outputs ??
    fail({ kind: "notOnDevnet", reason: `no implementation of ${read.definition.id} applies` })
  );
}

/// The outputs of `read` for `inputs`, by `implementation`. An amount output holds its base units,
/// its decimals and its mint, as Solana RPC returns a token amount.
export async function runRead(
  read: OfferedRead,
  implementation: string,
  inputs: ReadOutputs
): Promise<ReadOutputs> {
  const { id, version } = read.definition;
  const answer = await batchedRead({ interface: caretRange(id, version), implementation, inputs });

  return answer.outputs;
}

const ReadAmount = z.object({ amount: z.string(), uiAmountString: z.string() });

/// An amount output with its decimals placed.
export function decimalAmount(outputs: ReadOutputs, name: string): number {
  const parsed = ReadAmount.safeParse(outputs[name]);
  return parsed.success ? Number(parsed.data.uiAmountString) : fail(missing(name));
}

function missing(name: string) {
  return { kind: "notOnDevnet", reason: `the read has no ${name}` } as const;
}

/// An output that the interface types as a list of `string`s, or an empty list.
export function textList(outputs: ReadOutputs, name: string): string[] {
  const value = outputs[name];
  return Array.isArray(value) ? value.map(String) : [];
}

export function text(outputs: ReadOutputs, name: string): string {
  const value = outputs[name];
  return typeof value === "string" ? value : fail(missing(name));
}
