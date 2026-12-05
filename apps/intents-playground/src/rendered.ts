// The service's words for the form's latest plan: the display of its first intent and the sentence
// of each guarantee. The interface page shows them in place of its templates, so the page renders no
// template itself.

import { type Answer, isTextStep } from "@sdp/intents-client/service";
import { createStore } from "@sdp/intents-client/store";
import { useSyncExternalStore } from "react";

export interface Rendered {
  /// The plan request, as JSON, that the service rendered.
  request: string;
  display: string;
  guarantees: string[];
}

const latest = createStore<Rendered | null>(null);

/// What the service rendered for `request`, from the first step that it asks the caller to sign. A
/// service before the guarantee sentences answers none.
export function keepRendered(request: string, answer: Answer): void {
  const step = answer.next.kind === "sign" ? answer.next.steps[0] : undefined;
  if (step === undefined) return;

  const rendered = isTextStep(step)
    ? { display: step.display[0] ?? "", guarantees: (step.guarantees ?? []).flat() }
    : {
        display: step.intents[0]?.display ?? "",
        guarantees: step.intents.flatMap((planned) => planned.guarantees ?? []),
      };

  latest.set({ request, ...rendered });
}

/// The service's words for `request`, or `null` until it plans that request.
export function useRendered(request: string): Rendered | null {
  return useSyncExternalStore(latest.subscribe, () => {
    const rendered = latest.get();
    return rendered?.request === request ? rendered : null;
  });
}
