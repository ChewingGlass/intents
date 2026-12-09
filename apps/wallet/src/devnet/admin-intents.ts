// The bunker's admin intents, as the scope names them. The scope check has no exemption, so an
// admin intent runs only when the scope permits it.
//
// PLACEHOLDER: every rule below is a guess. Replace each one with the identifier that the admin
// intents milestone publishes in the `bunker` registry organization.

export type AdminIntent = "widenScope" | "narrowScope" | "setOwner" | "configure";

export const ADMIN_INTENT_RULE: Record<AdminIntent, string> = {
  widenScope: "impl:bunker/widen_scope",
  narrowScope: "impl:bunker/narrow_scope",
  setOwner: "impl:bunker/set_owner",
  configure: "impl:bunker/configure",
};
