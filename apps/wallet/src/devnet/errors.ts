// Every way a devnet call fails. `DevnetError` carries one failure, and `describe` must name each
// kind, so a new kind with no message breaks the build.

export type DevnetFailure =
  | { kind: "rpc"; method: string; reason: string }
  | { kind: "rateLimited"; method: string }
  | { kind: "transaction"; signature: string; reason: string }
  | {
      kind: "service";
      code: string;
      message: string;
      findings: readonly string[];
      logs: readonly string[];
    }
  | { kind: "wallet"; reason: string }
  | { kind: "staleNonce" }
  | { kind: "bookChanged" }
  | { kind: "notOnDevnet"; reason: string };

function assertNever(value: never): never {
  throw new Error(`unhandled failure ${JSON.stringify(value)}`);
}

export function describe(failure: DevnetFailure): string {
  switch (failure.kind) {
    case "rpc":
      return `Devnet refused ${failure.method}: ${failure.reason}`;
    case "rateLimited":
      return `Devnet is limiting requests (${failure.method}). Wait a moment and try again.`;
    case "transaction":
      return `The transaction failed: ${failure.reason}`;
    case "service":
      return [failure.message, ...failure.findings, ...failure.logs].join("\n");
    case "staleNonce":
      return "Another text on this lane ran first, so this one cannot. Review the new text and sign again.";
    case "bookChanged":
      return "The vault's labels changed after you signed, so this text expired. Review the new text and sign again.";
    case "wallet":
    case "notOnDevnet":
      return failure.reason;
    default:
      return assertNever(failure);
  }
}

export class DevnetError extends Error {
  constructor(readonly failure: DevnetFailure) {
    super(describe(failure));
  }
}

export function fail(failure: DevnetFailure): never {
  throw new DevnetError(failure);
}

/// Any failure as text.
export function describeUnknown(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
