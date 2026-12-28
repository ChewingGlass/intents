// Whether a bunker allows a publisher: in full, some of its actions, after a waiting change, or not.

import type { DelayedEdit } from "@/devnet/scope-change";
import type { CatalogPublisher } from "@/model/publisher-catalog";
import { rulesPermit } from "@/model/scope-rule";

export type PublisherStatus =
  | { kind: "allowed" }
  | { kind: "some"; count: number }
  | { kind: "waiting" }
  | { kind: "notAllowed" };

/// `waiting` is the change that waits for the delay, when this browser knows it.
export function publisherStatus(
  publisher: CatalogPublisher,
  rules: readonly string[],
  waiting: DelayedEdit | null
): PublisherStatus {
  const rule = `org:${publisher.name}`;
  if (rules.includes(rule)) return { kind: "allowed" };
  if (waiting?.kind === "widen" && waiting.add.includes(rule)) return { kind: "waiting" };

  const count = publisher.providers.filter((provider) =>
    rulesPermit(rules, provider.candidate)
  ).length;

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
