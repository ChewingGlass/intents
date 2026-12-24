import type { VerifyError } from "#/error";
import type { Account } from "#/types";

/// One call of a module entry: the accounts that it needs next, or its answer.
export type Round<T> = { fetch: string[] } | { answer: T };

/// Calls `next` with every account read so far, and reads the accounts that it asks for, until it
/// answers. It throws `exhausted` after `maxRounds` calls, or when a call asks for no account.
export async function fetchRounds<T>(
  next: (accounts: ReadonlyMap<string, Account | null>) => Round<T>,
  read: (addresses: string[]) => Promise<readonly (Account | null | undefined)[]>,
  maxRounds: number,
  exhausted: () => VerifyError
): Promise<T> {
  const accounts = new Map<string, Account | null>();

  for (let round = 0; round < maxRounds; round += 1) {
    const step = next(accounts);
    if ("answer" in step) return step.answer;
    if (step.fetch.length === 0) break;

    const fetched = await read(step.fetch);
    for (const [index, address] of step.fetch.entries()) {
      accounts.set(address, fetched[index] ?? null);
    }
  }

  throw exhausted();
}
