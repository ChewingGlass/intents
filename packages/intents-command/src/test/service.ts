// An intents service for tests, over the implementation documents that a test sets. `matches` runs
// the `applies` checks that read only inputs, and fails each check that reads the chain. `reads`
// answers each read that `answers` accepts, with the `minOut` that `minOut` gives. Each route counts
// its calls.

import type {
  BatchedAnswer,
  BatchedRead,
  Candidate,
  ImplementationInput,
  ReadBinding,
  Recipe,
} from "@intents/client/service";

import { ReadBatch } from "#/fill/read-batch";
import type { CommandService } from "#/fill/service";

export interface TestImplementation {
  id: string;
  version: string;
  implements: string;
  applies?: Record<string, unknown>[];
  reads?: Record<string, string | ReadBinding>;
  inputs?: ImplementationInput[];
  recipe?: Recipe;
}

export const serviceState = {
  implementations: [] as TestImplementation[],
  answers: (_read: BatchedRead): boolean => false,
  minOut: (_read: BatchedRead): string => "1000",
  /// Outputs that a read gives besides `minOut`, such as a route read's pool.
  outputs: (_read: BatchedRead): Record<string, unknown> => ({}),
  calls: { matches: 0, reads: 0 },
};

export function resetService(implementations: TestImplementation[]) {
  serviceState.implementations = implementations;
  serviceState.answers = () => false;
  serviceState.minOut = () => "1000";
  serviceState.outputs = () => ({});
  serviceState.calls = { matches: 0, reads: 0 };
}

function inputValue(template: unknown, inputs: Record<string, unknown>): unknown {
  const name = typeof template === "string" ? /^\{inputs\.(\w+)\}$/.exec(template)?.[1] : undefined;
  return name === undefined ? template : (inputs[name] ?? null);
}

function holds(check: Record<string, unknown>, inputs: Record<string, unknown>): boolean {
  if (!("value" in check)) return false;

  const value = inputValue(check.value, inputs);
  if ("present" in check) return (value !== null) === check.present;
  if ("equals" in check) return value === check.equals;
  if ("notEquals" in check) return value !== check.notEquals;
  return false;
}

function candidate(implementation: TestImplementation, inputs: Record<string, unknown>): Candidate {
  const applies = (implementation.applies ?? []).every((check) => holds(check, inputs));
  return {
    id: implementation.id,
    version: implementation.version,
    recipe: implementation.recipe ?? "program",
    approved: true,
    deprecation: null,
    restrictions: "notStated",
    newestRestrictions: null,
    status: applies ? "applies" : "doesNotApply",
    reason: null,
    inputs: null,
  };
}

function answer(read: BatchedRead): BatchedAnswer {
  if (!serviceState.answers(read))
    return { error: { code: "readFailed", message: "the read does not answer" } };

  const minOut = {
    amount: serviceState.minOut(read),
    decimals: 6,
    uiAmountString: "0.001",
    mint: String(read.inputs.buy),
  };

  return {
    interface: read.interface,
    implementation: read.implementation ?? "",
    recipe: "read",
    outputs: { minOut, ...serviceState.outputs(read) },
    rawOutputs: "",
    message: "",
    display: "",
  };
}

const testService = {
  matches: async (
    interfaceId: string,
    _version: string,
    body: { inputs: Record<string, unknown> }
  ) => {
    serviceState.calls.matches += 1;
    return serviceState.implementations
      .filter((implementation) => implementation.implements.startsWith(`${interfaceId}@`))
      .map((implementation) => candidate(implementation, body.inputs));
  },
  reads: async (reads: BatchedRead[]) => {
    serviceState.calls.reads += 1;
    return { reads: reads.map(answer), rpcCalls: {} };
  },
};

const reads = new ReadBatch(testService);

export const testCommandService: CommandService = {
  matches: testService.matches,
  read: (read) => reads.read(read),
  implementationDocument: async (id, version) => {
    const document = serviceState.implementations.find(
      (implementation) => implementation.id === id && implementation.version === version
    );
    if (document === undefined) throw new Error(`no implementation ${id}@${version}`);
    return document;
  },
  mintDecimals: async (mint) => (mint === "11111111111111111111111111111111" ? 9 : 6),
  newKey: () => Promise.reject(new Error("the tests make no new key")),
  proposalRent: async () => "0",
};
