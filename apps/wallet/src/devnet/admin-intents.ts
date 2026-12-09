// The bunker's admin intents (`intents/definitions/bunker`), as the scope names them. The scope check
// has no exemption, so an admin intent runs only when the scope permits it. The rule strings are
// the ones in `crates/bunker-text/src/scope/admin.rs`.

import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";

export type AdminIntent = "widenScope" | "narrowScope" | "setOwner" | "configure";

export const SET_OWNER_RULE = {
  [OWNER_ED25519]: "impl:bunker/bunker.owner.set.ed25519@1.0.0",
  [OWNER_ML_DSA_44]: "impl:bunker/bunker.owner.set.mlDsa44@1.0.0",
} as const;

/// The rules that permit each admin intent. `owner.set` has one implementation for each owner kind.
export const ADMIN_INTENT_RULES: Record<AdminIntent, readonly string[]> = {
  widenScope: ["impl:bunker/bunker.scope.widen@1.0.0"],
  narrowScope: ["impl:bunker/bunker.scope.narrow@1.0.0"],
  setOwner: Object.values(SET_OWNER_RULE),
  configure: ["impl:bunker/bunker.settings.configure@1.0.0"],
};
