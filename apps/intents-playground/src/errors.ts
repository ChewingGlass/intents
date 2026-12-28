import { ServiceError } from "@intents/client/service";

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/// A service error with its findings or its program logs.
export function describe(error: unknown): string {
  if (!(error instanceof ServiceError)) return errorMessage(error);

  const details = error.details as { rendered?: string; logs?: string[] } | null;
  const extra = details?.rendered ?? details?.logs?.slice(-8).join("\n");

  return extra === undefined ? error.message : `${error.message}\n\n${extra}`;
}

/// The form field that an `invalidRequest` names, and what to do in it. The service names a field
/// only in its message, so the page reads the message for the fields that it knows.
const FIELD_PROBLEMS: { pattern: RegExp; problem: string }[] = [
  { pattern: /\bpayer\b/, problem: "Choose a fee payer with a base58 address." },
];

export function fieldProblem(error: { code: string; message: string }): string | null {
  if (error.code !== "invalidRequest") return null;

  return FIELD_PROBLEMS.find(({ pattern }) => pattern.test(error.message))?.problem ?? null;
}
