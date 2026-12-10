// The probes that a command wants and the cache does not hold, asked of the service at a rest. A
// probe that fails is unknown, and shows nothing.

import type { Candidate } from "@sdp/intents-client/service";
import type { SlotContext } from "#/choices";
import type { CommandContext } from "#/context";
import type { Parsed } from "#/parse";
import { type ProbeRefusal, type ProbeResult, type Probes, wantedProbes } from "#/probes";
import { type RowRead, reportedText, wantedRowReads } from "#/row-reads";
import { probedCandidates } from "./prepare";
import type { CommandService } from "./service";

function resultOf(candidates: Candidate[]): ProbeResult {
  const approved = candidates.filter((candidate) => candidate.approved);
  if (approved.some((candidate) => candidate.status === "applies")) return { kind: "applies" };

  const refusals = approved.flatMap((candidate): ProbeRefusal[] => {
    const { input, message } = candidate.failed ?? {};
    return input == null || message == null ? [] : [{ input, message }];
  });
  const everyNamed = refusals.length > 0 && refusals.length === approved.length;

  return everyNamed ? { kind: "refused", refusals } : { kind: "unknown" };
}

/// A row read's answer: the row fits when the read reports the value that the command holds.
async function rowResult(
  read: RowRead,
  slot: SlotContext,
  service: CommandService
): Promise<ProbeResult> {
  try {
    const answer = await service.read(read.read);
    const reported = answer.outputs[read.output];
    if (typeof reported !== "string") return { kind: "unknown" };
    if (reported === read.expected) return { kind: "applies" };

    const message = reportedText(slot, read.output, reported);
    return { kind: "refused", refusals: [{ input: read.row, message }] };
  } catch {
    return { kind: "unknown" };
  }
}

/// The cache with the command's missing probes added.
export async function probesOf(
  parsed: Parsed,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<Probes> {
  const missing = wantedProbes(parsed, context).filter((probe) => !context.probes.has(probe.key));

  const answered = await Promise.all(
    missing.map(async (probe) => {
      const result = await probedCandidates(probe.parsed, context, service, feePayer).then(
        resultOf,
        (): ProbeResult => ({ kind: "unknown" })
      );
      return [probe.key, result] as const;
    })
  );
  const { action } = parsed;
  const slot =
    action === null ? null : { context, action, values: parsed.values, acting: parsed.acting };
  const reads = wantedRowReads(parsed, context).filter((read) => !context.probes.has(read.key));
  const rows = await Promise.all(
    reads.map(async (read) =>
      slot === null ? null : ([read.key, await rowResult(read, slot, service)] as const)
    )
  );
  const readAnswers = rows.filter((row) => row !== null);

  return new Map([...context.probes, ...answered, ...readAnswers]);
}

/// Whether the command wants a probe that the cache does not hold.
export const probesWanted = (parsed: Parsed, context: CommandContext): boolean =>
  [...wantedProbes(parsed, context), ...wantedRowReads(parsed, context)].some(
    (probe) => !context.probes.has(probe.key)
  );
