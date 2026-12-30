// The intent form's state, and the intent and plan request that it writes (`DESIGN.md`, 4.1).

import type { InterfaceDocument, ListedInterface } from "@intents/client/service";

/// What the person typed into each input, by input name. An amount is a decimal.
export type FormValues = Record<string, string>;

/// JSON text as its value, or the text itself when it does not parse, so that the service names the
/// mistake.
function parsed(text: string): object | string {
  try {
    return JSON.parse(text) as object;
  } catch {
    return text;
  }
}

/// The inputs as an intent writes them. An amount is a decimal, which the service converts to the
/// base units of its mint, and a stated intent is its JSON. A required input that is
/// empty is left out, so that the service names it. An input of `chained` takes its value there and
/// not from the form.
export function intentInputs(
  document: InterfaceDocument,
  values: FormValues,
  chained: Readonly<Record<string, unknown>>
): Record<string, unknown> {
  const entries = document.inputs.flatMap((input): [string, unknown][] => {
    if (input.name in chained) return [[input.name, chained[input.name]]];

    const text = (values[input.name] ?? "").trim();

    if (text === "") {
      return input.optional ? [[input.name, null]] : [];
    }

    if (input.type === "intent") {
      return [[input.name, parsed(text)]];
    }

    return [[input.name, input.amountMint === null ? text : { decimal: text }]];
  });

  return Object.fromEntries(entries);
}

/// `solana.org/token.transfer@^1` for version `1.2.0`.
export function caretRange(id: string, version: string): string {
  return `${id}@^${version.split(".")[0]}`;
}

export function intentJson(
  listed: ListedInterface,
  inputs: Record<string, unknown>,
  implementation: { id: string; version: string } | null
) {
  return {
    spec: "intents@1",
    kind: "intent",
    interface: caretRange(listed.id ?? "", listed.shown ?? "1.0.0"),
    implementation:
      implementation === null ? null : caretRange(implementation.id, implementation.version),
    inputs,
  };
}

/// What `prepare` returns: a compiled transaction, or the instructions alone.
export type Output = "transaction" | "instructions";

/// A plan's intents leave out `spec` and `kind`, which the plan states once.
function planned(intent: object): object {
  const { spec: _spec, kind: _kind, ...rest } = intent as Record<string, unknown>;

  return rest;
}

/// The plan of `intents`, in the order that they run. A provider's signed transaction is the whole
/// plan, so it runs without the registry and returns a transaction. `reviewer` is the connected
/// wallet, which the page signs as, so the text prints own labels only for an account that the person
/// holds. With no connected wallet the request names no reviewer, and the text prints none.
export function planRequest(
  intents: object[],
  feePayer: string,
  output: Output,
  frozen: boolean,
  reviewer: string | null
) {
  const options = frozen
    ? { delivery: "builtOnly" }
    : output === "instructions"
      ? { output }
      : null;

  return {
    spec: "intents@1",
    kind: "plan",
    payers: { fee: feePayer },
    ...(reviewer === null ? {} : { reviewer }),
    ...(options === null ? {} : { options }),
    intents: intents.map(planned),
  };
}
