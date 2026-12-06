// What the X-ray (`XRay.tsx`) says about one command: the onchain check that covers each guarantee.
// It reads only the definitions and the plan, so no action has words of its own here.

import type { PostCondition } from "@sdp/intents-client/service";

/// How the X-ray names an address, and the decimals of a mint when the page knows them.
export interface Naming {
  name: (address: string) => string;
  decimals: (mint: string) => number | null;
}

/// `rebuild`: the registry builds the instructions again and refuses any difference, which keeps
/// what they call. `afterRun`: the registry records the bounded values before the run, and
/// `assert_intent` compares the accounts with that record after it.
export type Coverage = "rebuild" | "afterRun";

export interface CoveredGuarantee {
  sentence: string;
  /// The index of its postcondition: the interface's first, then the implementation's.
  condition: number;
  coverage: Coverage;
}

function coverageOf(condition: PostCondition): Coverage {
  return "invokesOnly" in condition ? "rebuild" : "afterRun";
}

/// The spec words one sentence for each postcondition, in this order. A text whose sentences do not
/// line up with the postconditions, such as one with several intents, gives null.
export function coveredGuarantees(
  sentences: readonly string[],
  conditions: readonly PostCondition[]
): CoveredGuarantee[] | null {
  if (sentences.length !== conditions.length) return null;

  return conditions.map((condition, index) => ({
    sentence: sentences[index] ?? "",
    condition: index,
    coverage: coverageOf(condition),
  }));
}
