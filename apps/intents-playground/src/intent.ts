// The intent form's state, and the intent and plan request that it writes (`DESIGN.md`, 4.1).

import type { InterfaceDocument, ListedInterface } from "@intents/client/service";

/// What the person typed into each input, by input name. An amount is a decimal.
export type FormValues = Record<string, string>;

export interface IntentOptions {
  verifyIntent: boolean;
  assertions: boolean;
}

/// An amount as a decimal, which the service converts to the base units of its mint.
export interface DecimalAmount {
  decimal: string;
}

type InputValue = string | DecimalAmount | object | null;

/// JSON text as its value, or the text itself when it does not parse, so that the service names the
/// mistake.
function parsed(text: string): object | string {
  try {
    return JSON.parse(text) as object;
  } catch {
    return text;
  }
}

/// The inputs as an intent writes them. An amount is a decimal, and a stated intent is its JSON. A
/// required input that is empty is left out, so that the service names it.
export function intentInputs(
  document: InterfaceDocument,
  values: FormValues
): Record<string, InputValue> {
  const entries = document.inputs.flatMap((input): [string, InputValue][] => {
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

/// The form key of the output intent of an intent output.
export function outputIntentKey(output: string): string {
  return `outputIntent:${output}`;
}

/// The output intent of each intent output that the form holds, as JSON, in the order of the outputs.
function outputIntents(document: InterfaceDocument, values: FormValues): (object | string)[] {
  return document.outputs
    .filter((output) => output.type === "intent")
    .map((output) => (values[outputIntentKey(output.name)] ?? "").trim())
    .filter((text) => text !== "")
    .map(parsed);
}

/// `chewing.glass/token.transfer@^1` for version `1.2.0`.
export function caretRange(id: string, version: string): string {
  return `${id}@^${version.split(".")[0]}`;
}

export function intentJson(
  listed: ListedInterface,
  document: InterfaceDocument,
  values: FormValues,
  implementation: { id: string; version: string } | null,
  options: IntentOptions
) {
  const changed = Object.entries(options).filter(([, value]) => !value);

  return {
    spec: "intents@1",
    kind: "intent",
    interface: caretRange(listed.id ?? "", listed.shown ?? "1.0.0"),
    implementation:
      implementation === null ? null : caretRange(implementation.id, implementation.version),
    inputs: intentInputs(document, values),
    ...(changed.length > 0 ? { options: Object.fromEntries(changed) } : {}),
    ...(outputIntents(document, values).length > 0
      ? { outputIntents: outputIntents(document, values) }
      : {}),
  };
}

/// What `prepare` returns: a compiled transaction, or the instructions alone.
export type Output = "transaction" | "instructions";

/// A plan's intents leave out `spec` and `kind`, which the plan states once.
export function planRequest(intent: object, feePayer: string, output: Output) {
  const { spec: _spec, kind: _kind, ...planned } = intent as Record<string, unknown>;

  return {
    spec: "intents@1",
    kind: "plan",
    payers: { fee: feePayer },
    ...(output === "instructions" ? { options: { output } } : {}),
    intents: [planned],
  };
}
