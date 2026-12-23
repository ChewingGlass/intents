// The service's words for the form's latest plan: the display of each intent and the sentence
// of each guarantee, as `displayWords` writes them around the signed text. The interface page shows
// them in place of its templates, so the page renders no template itself.

import type { Answer, SignStep } from "@intents/client/service";
import { createStore } from "@intents/client/store";
import { displayWords } from "@intents/command/model/display-words";
import { useSyncExternalStore } from "react";

export interface Rendered {
  /// The plan request, as JSON, that the service rendered.
  request: string;
  intents: RenderedIntent[];
}

export interface RenderedIntent {
  display: string;
  guarantees: string[];
}

/// A service before the guarantee sentences answers none.
export function renderedIntent(
  planned: Pick<SignStep["intents"][number], "display" | "guarantees">
): RenderedIntent {
  return {
    display: displayWords(planned.display),
    guarantees: (planned.guarantees ?? []).map(displayWords),
  };
}

const latest = createStore<Rendered | null>(null);

/// What the service rendered for `request`, from the first step that it asks the caller to sign.
export function keepRendered(request: string, answer: Answer): void {
  const step = answer.next.kind === "sign" ? answer.next.steps[0] : undefined;
  if (step === undefined) return;

  latest.set({
    request,
    intents: step.intents.map(renderedIntent),
  });
}

/// The service's words for `request`, or `null` until it plans that request.
export function useRendered(request: string): Rendered | null {
  return useSyncExternalStore(latest.subscribe, () => {
    const rendered = latest.get();
    return rendered?.request === request ? rendered : null;
  });
}
