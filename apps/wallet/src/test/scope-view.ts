// A bunker's own scope for tests: the default list, controlled by the test wallet's vault.

import { VAULT } from "@intents/command/test/wallet";

import type { ScopeView } from "@/devnet/scope";

export const OWN_SCOPE: ScopeView = {
  address: "Scope",
  lock: "editable",
  authority: VAULT,
  kind: "own",
  creator: VAULT,
  maximumAge: 300,
  loosenDelayHours: 0,
  minimumVersionAgeSeconds: 0n,
  minimumBuilderAgeSlots: 0n,
  follows: null,
  guards: [],
  rules: [{ rule: "org:solana.org", limits: [] }],
  restrictions: [],
};
