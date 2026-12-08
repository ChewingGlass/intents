/** What the rest of the stack sees of an owner: a kind, an identity and a signature. */
export interface OwnerSigner {
  /** The `owner_kind` byte of the bunker. */
  readonly kind: number;
  /** The 32 bytes that the bunker stores as `owner`. */
  readonly identity: Uint8Array;
  sign(message: Uint8Array): Uint8Array;
}
