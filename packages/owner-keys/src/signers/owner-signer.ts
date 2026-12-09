/** What the rest of the stack sees of an owner: a kind and an identity. */
export interface OwnerIdentity {
  /** The `owner_kind` byte of the bunker. */
  readonly kind: number;
  /** The 32 bytes that the bunker stores as `owner`. */
  readonly identity: Uint8Array;
}
