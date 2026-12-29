// The one-way changes that wait for the owner's confirmation. `signPlanned` asks with `confirmOneWay`
// before the owner's wallet signs, and the page shows the request in `OneWayConfirmation`. One
// request shows at a time.

import type { OneWayConfirmation } from "@/devnet/scope-lockout";

export interface OneWayRequest {
  /// Counts the requests, so a new request starts with an empty name field.
  id: number;
  change: OneWayConfirmation;
  settle: (confirmed: boolean) => void;
}

let shown: OneWayRequest | null = null;
let requests = 0;
let waiting: Promise<unknown> = Promise.resolve();
const listeners = new Set<() => void>();

function show(request: OneWayRequest | null): void {
  shown = request;
  for (const listener of listeners) listener();
}

export function subscribeToOneWay(listener: () => void): () => void {
  listeners.add(listener);

  return () => listeners.delete(listener);
}

export const shownOneWay = (): OneWayRequest | null => shown;

/// Resolves true when the owner confirms `change`. A later request waits for the earlier one.
export function confirmOneWay(change: OneWayConfirmation): Promise<boolean> {
  const answer = waiting.then(
    () =>
      new Promise<boolean>((resolve) => {
        requests += 1;
        const request: OneWayRequest = {
          id: requests,
          change,
          settle: (confirmed) => {
            if (shown !== request) return;

            show(null);
            resolve(confirmed);
          },
        };

        show(request);
      })
  );

  waiting = answer;

  return answer;
}
