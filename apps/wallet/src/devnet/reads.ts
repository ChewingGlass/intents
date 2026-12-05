// The read interfaces that the page runs through the service (`POST /v1/read`), found by name in what
// the registry offers. The implementation of a read is its one approved implementation, or the one
// whose `applies` hints match the inputs. That choice never changes for the same inputs, so the page
// keeps it.

import type { InterfaceDefinition } from "@sdp/intents-client/service";
import { z } from "zod";

import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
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

const chosen = new Map<string, Promise<string | null>>();

/// The implementation range of `read` that applies to `inputs`. `payer` is any address, because a
/// read pays nothing.
export async function readImplementation(
  read: OfferedRead,
  inputs: ReadOutputs,
  payer: string
): Promise<string> {
  const [only, second] = read.implementations;
  if (only !== undefined && second === undefined) return caretRange(only.id, only.version);

  return (
    (await applyingImplementation(read, inputs, payer)) ??
    fail({ kind: "notOnDevnet", reason: `no implementation of ${read.definition.id} applies` })
  );
}

/// The one implementation of `read` whose `applies` hints hold for `inputs`, by the service's
/// check, or `null` when none does.
export function applyingImplementation(
  read: OfferedRead,
  inputs: ReadOutputs,
  payer: string
): Promise<string | null> {
  const key = `${read.definition.id}@${read.definition.version}:${JSON.stringify(inputs)}`;
  const found = chosen.get(key);
  if (found !== undefined) return found;

  const choice = matchingImplementation(read, inputs, payer);
  choice.catch(() => chosen.delete(key));
  chosen.set(key, choice);

  return choice;
}

async function matchingImplementation(read: OfferedRead, inputs: ReadOutputs, payer: string) {
  const { id, version } = read.definition;
  const candidates = await serviceCall(() =>
    service.matches(id, version, { inputs, payers: { fee: payer } })
  );
  const applied = candidates.filter(
    (candidate) => candidate.approved && candidate.status === "applies"
  );
  const [only, second] = applied;
  if (second !== undefined)
    return fail({
      kind: "notOnDevnet",
      reason: `${applied.length} implementations of ${id} apply`,
    });

  return only === undefined ? null : caretRange(only.id, only.version);
}

/// The outputs of `read` for `inputs`, by `implementation`. An amount output holds its base units,
/// its decimals and its mint, as Solana RPC returns a token amount.
export async function runRead(
  read: OfferedRead,
  implementation: string,
  inputs: ReadOutputs
): Promise<ReadOutputs> {
  const { id, version } = read.definition;
  const answer = await serviceCall(() =>
    service.read({ interface: caretRange(id, version), implementation, inputs })
  );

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
