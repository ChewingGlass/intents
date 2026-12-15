// The settings change that the page runs as a Bunker request, as the settings dialog shows it.

import { createStore } from "@intents/client/store";

export type SettingsChange = { kind: "lifetime"; seconds: number } | { kind: "allowPlayground" };

const current = createStore<(SettingsChange & { serial: number }) | null>(null);
let serial = 0;

export const settingsRuns = {
  get: current.get,
  subscribe: current.subscribe,
  start: (change: SettingsChange) => {
    serial += 1;
    current.set({ ...change, serial });
  },
  close: () => current.set(null),
};

export const PLAYGROUND_SCOPE_ENTRY = "org:chewing.glass";

const MAX_MESSAGE_AGE_SECONDS = 4_294_967_295;

export function lifetimeProblem(seconds: number): string | null {
  return Number.isInteger(seconds) && seconds > 0 && seconds <= MAX_MESSAGE_AGE_SECONDS
    ? null
    : `A lifetime is a whole number of seconds from 1 to ${MAX_MESSAGE_AGE_SECONDS}.`;
}

/// A plan of one scope change. The Vector wallet's system wallet is the authority of its own scope,
/// and the owner signs the text.
export function settingsRequest(
  bunker: { systemWallet: string; scope: string },
  owner: string,
  change: SettingsChange
) {
  const inputs = { scope: bunker.scope, authority: bunker.systemWallet };
  const intent =
    change.kind === "lifetime"
      ? {
          interface: "chewing.glass/scope.setMaxMessageAge@^1",
          implementation: "chewing.glass/intents.scope.setMaxMessageAge@^1",
          inputs: { ...inputs, seconds: String(change.seconds) },
        }
      : {
          interface: "chewing.glass/scope.widen@^1",
          implementation: "chewing.glass/intents.scope.widen@^1",
          inputs: { ...inputs, entries: [PLAYGROUND_SCOPE_ENTRY] },
        };

  return { spec: "intents@1", kind: "plan", payers: { fee: owner }, intents: [intent] };
}
