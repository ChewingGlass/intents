// The bunker's admin intents (`definitions/bunker`), as the scope names them. The scope check
// has no exemption, so an admin intent runs only when the scope permits it. The rule strings are
// the ones in `crates/bunker-text/src/scope/admin.rs`.

export type AdminIntent = "widenScope" | "narrowScope" | "setOwner" | "configure";

/// `owner.set` has one implementation, because only an Ed25519 owner signs its `set_owner`.
export const SET_OWNER_RULE = "impl:bunker/bunker.owner.set.ed25519@1.0.0";

/// The rules that permit each admin intent.
export const ADMIN_INTENT_RULES: Record<AdminIntent, readonly string[]> = {
  widenScope: ["impl:bunker/bunker.scope.widen@1.0.0"],
  narrowScope: ["impl:bunker/bunker.scope.narrow@1.0.0"],
  setOwner: [SET_OWNER_RULE],
  configure: ["impl:bunker/bunker.settings.configure@1.0.0"],
};
