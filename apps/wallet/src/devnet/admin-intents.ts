// The bunker's admin intents (`definitions/bunker`), as the scope names them. The scope check
// has no exemption, so an admin intent runs only when the scope permits it. The rule strings are
// the ones in `crates/bunker-text/src/scope/admin.rs`.

export type AdminIntent = "widenScope" | "narrowScope" | "proposeOwner" | "configure";

/// `owner.propose` has one implementation, and the new owner's kind is one of its inputs.
export const PROPOSE_OWNER_RULE = "impl:bunker/bunker.owner.propose@1.0.0";
export const ADMIN_ORGANIZATION_RULE = "org:bunker";

/// The rules that permit each admin intent.
export const ADMIN_INTENT_RULES: Record<AdminIntent, readonly string[]> = {
  widenScope: ["impl:bunker/bunker.scope.widen@1.0.0"],
  narrowScope: ["impl:bunker/bunker.scope.narrow@1.0.0"],
  proposeOwner: [PROPOSE_OWNER_RULE],
  configure: ["impl:bunker/bunker.settings.configure@1.0.0"],
};
