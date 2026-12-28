import type { CommandContext } from "@intents/command/context";
import { NO_FITS } from "@intents/command/fill/fit";
import type { Matches } from "@intents/command/fill/prepare";
import { type Lookups, NO_LOOKUPS } from "@intents/command/lookups";
import { NO_PROBES, type Probes } from "@intents/command/probes";
import { NO_QUOTES, type Quotes } from "@intents/command/quotes";
import { type Dispatch, type SetStateAction, useEffect } from "react";

import type { Flow } from "./Flow";

/// The flow's answers, which the context carries back to the box, so the next render reads the
/// command with them.
export interface Readings {
  matches: Matches;
  fits: CommandContext["fits"];
  quotes: Quotes;
  lookups: Lookups;
  probes: Probes;
}

export const NO_READINGS: Readings = {
  matches: new Map(),
  fits: NO_FITS,
  quotes: NO_QUOTES,
  lookups: NO_LOOKUPS,
  probes: NO_PROBES,
};

/// Keeps the flow's latest answers. A flow without probes keeps the last ones.
export function useFlowReadings(flow: Flow, setReadings: Dispatch<SetStateAction<Readings>>) {
  useEffect(
    () => setReadings((current) => ({ ...current, matches: flow.matches })),
    [flow.matches, setReadings]
  );
  useEffect(
    () => setReadings((current) => ({ ...current, quotes: flow.quotes })),
    [flow.quotes, setReadings]
  );
  useEffect(
    () => setReadings((current) => ({ ...current, lookups: flow.lookups })),
    [flow.lookups, setReadings]
  );
  useEffect(() => {
    const probes = flow.probes;
    if (probes !== null) setReadings((current) => ({ ...current, probes }));
  }, [flow.probes, setReadings]);
}
