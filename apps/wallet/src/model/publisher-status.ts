// Whether a bunker allows a publisher: in full, some of its actions, after a waiting change, or not.

import type { WaitingChange } from "@/devnet/scope-change";
import type { CatalogPublisher } from "@/model/publisher-catalog";
import { type ScopeRules, scopePermits } from "@/model/scope-rule";

export type PublisherStatus =
  | { kind: "allowed" }
  | { kind: "some"; count: number }
  | { kind: "waiting" }
  | { kind: "notAllowed" };

/// `waiting` is the change that waits for the delay, when this browser knows it. A publisher that a
/// deny cuts reads as some of its actions.
export function publisherStatus(
  publisher: CatalogPublisher,
  scope: ScopeRules,
  waiting: Pick<WaitingChange, "added"> | null
): PublisherStatus {
  const rule = `org:${publisher.name}`;
  const count = publisher.providers.filter((provider) =>
    scopePermits(scope, provider.candidate)
  ).length;
  if (scope.allows.includes(rule) && count === publisher.providers.length)
    return { kind: "allowed" };
  if (waiting?.added.includes(rule) === true) return { kind: "waiting" };

  return count === 0 ? { kind: "notAllowed" } : { kind: "some", count };
}

export function statusText(status: PublisherStatus): string {
  switch (status.kind) {
    case "allowed":
      return "Allowed";
    case "some":
      return status.count === 1 ? "1 action allowed" : `${status.count} actions allowed`;
    case "waiting":
      return "Allowed after the wait";
    case "notAllowed":
      return "Not allowed";
    default:
      return status satisfies never;
  }
}
