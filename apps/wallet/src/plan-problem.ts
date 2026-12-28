import type { PlanProblem } from "@intents/command/problem-lines";

import type { Flow } from "./Flow";

/// The plan's problem, as the problem lines show it.
export function planProblem(flow: Flow): PlanProblem {
  const { preview } = flow;
  switch (preview.kind) {
    case "problem":
      return { kind: "problem", key: preview.key, message: preview.message };
    case "failed":
      return { kind: "failed", message: preview.message };
    case "incomplete":
    case "planning":
      return { kind: "none" };
    case "ready":
      return flow.signingFailure === null
        ? { kind: "none" }
        : { kind: "failed", message: flow.signingFailure };
  }
}
