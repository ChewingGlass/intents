// The message lifetime that the page saves. The run sends one `bunker/settings.configure`, and the
// Try it panel runs it, as it runs the labels of a label run.

import { createStore } from "@sdp/intents-client/store";

const current = createStore<{ serial: number; seconds: number } | null>(null);
let serial = 0;

export const settingsRuns = {
  get: current.get,
  subscribe: current.subscribe,
  start: (seconds: number) => {
    serial += 1;
    current.set({ serial, seconds });
  },
  close: () => current.set(null),
};
