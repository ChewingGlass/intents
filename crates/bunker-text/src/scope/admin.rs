//! The scope rules of the `bunker` organization's admin intents (`definitions/bunker`). Each names
//! one implementation version, because a wallet offers an admin intent only as an `impl:` rule.
//! Its organization's authority is the bunker program's upgrade authority.

/// The organization that publishes the admin intents.
pub const ADMIN_ORGANIZATION: &str = "bunker";

/// `bunker/owner.set` has one implementation, because only an Ed25519 owner signs its `set_owner`.
pub const SET_OWNER_ED25519_RULE: &str = "impl:bunker/bunker.owner.set.ed25519@1.0.0";
pub const CONFIGURE_RULE: &str = "impl:bunker/bunker.settings.configure@1.0.0";
pub const WIDEN_SCOPE_RULE: &str = "impl:bunker/bunker.scope.widen@1.0.0";
pub const NARROW_SCOPE_RULE: &str = "impl:bunker/bunker.scope.narrow@1.0.0";
pub const ADD_VAULT_RULE: &str = "impl:bunker/bunker.vault.add@1.0.0";
pub const SET_CONFIG_AUTHORITY_RULE: &str = "impl:bunker/bunker.configAuthority.set@1.0.0";
