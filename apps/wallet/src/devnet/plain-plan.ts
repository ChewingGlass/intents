// The same intent for a plain wallet. The request names no Vector account and no relay, and the
// acting address pays its own fee, so the service answers with a transaction that the address signs.

import { fromBase64 } from "@sdp/intents-client/encoding";
import type { Answer, LabelEntry, Plan, SignStep } from "@sdp/intents-client/service";
import { short } from "@sdp/intents-command/model/addresses";
import { z } from "zod";

import { CLUSTER, service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import { instructionName, programIdls } from "@/devnet/idl";
import { serviceCall } from "@/devnet/service-call";

const VectorRequest = z.object({
  plan: z.object({
    spec: z.string(),
    kind: z.string(),
    cluster: z.string().optional(),
    intents: z.array(z.unknown()),
  }),
});

/// A native program publishes no IDL, and no label list names the System Program.
const NATIVE_PROGRAMS: Record<string, string> = {
  "11111111111111111111111111111111": "System",
};

export interface PlainRequest {
  spec: string;
  kind: string;
  cluster: string | undefined;
  payers: { fee: string };
  intents: unknown[];
}

/// The plain request for the acting address `vault`, from the request that the page prepared.
export function plainRequest(prepared: Record<string, unknown>, vault: string): PlainRequest {
  const { spec, kind, cluster, intents } = VectorRequest.parse(prepared).plan;

  return { spec, kind, cluster: cluster ?? CLUSTER, payers: { fee: vault }, intents };
}

/// Where an instruction sits in its intent's segment.
export type InstructionRole = "begin" | "built" | "end";

export interface InstructionRow {
  program: string;
  /// The instruction's name, from the registry's segment or the program's IDL.
  name: string | null;
  accounts: number;
  role: InstructionRole;
}

export interface PlainPlan {
  answer: Answer;
  rows: InstructionRow[];
}

/// A segment is the intent's `begin_intent`, the instructions that its recipe built, then its
/// `end_intent`, so an instruction past the span and before the next segment is the end.
function roleAt(intents: Plan["intents"], index: number): InstructionRole {
  if (intents.some((intent) => intent.verify === index)) return "begin";
  if (intents.some((intent) => index >= intent.span.start && index < intent.span.end))
    return "built";

  return "end";
}

const ROLE_NAME: Record<InstructionRole, string | null> = {
  begin: "begin_intent",
  built: null,
  end: "end_intent",
};

async function rowsOf(step: SignStep, lists: readonly LabelEntry[]): Promise<InstructionRow[]> {
  const instructions = step.instructions ?? [];
  const programs = [...new Set(instructions.map((instruction) => instruction.programAddress))];
  const idls = await programIdls(programs);
  const labelled = (program: string) =>
    lists.find((entry) => entry.kind === "program" && entry.address === program)?.label;

  return instructions.map((instruction, index) => {
    const program = instruction.programAddress;
    const idl = idls.get(program);
    const role = roleAt(step.intents, index);

    return {
      program: labelled(program) ?? idl?.name ?? NATIVE_PROGRAMS[program] ?? short(program),
      name:
        ROLE_NAME[role] ??
        (idl === undefined ? null : instructionName(idl, fromBase64(instruction.data))),
      accounts: instruction.accounts.length,
      role,
    };
  });
}

export async function planPlain(
  request: PlainRequest,
  lists: readonly LabelEntry[]
): Promise<PlainPlan> {
  const answer = await serviceCall(() => service.start(request));
  const step = answer.next.kind === "sign" ? answer.next.steps[0] : undefined;

  if (step === undefined || step.signs !== "transaction")
    return fail({ kind: "wallet", reason: "The service did not return a transaction to sign." });

  return { answer, rows: await rowsOf(step, lists) };
}
