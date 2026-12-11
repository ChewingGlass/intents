import { createStore } from "@sdp/intents-client/store";

type SettingsChange = { kind: "lifetime"; seconds: number } | { kind: "allowPlayground" };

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
