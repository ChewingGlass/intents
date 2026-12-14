/** What the rest of the stack sees of an owner: a kind and an identity. */
export interface OwnerIdentity {
  /** The owner scheme: 0 for Ed25519, 1 for ML-DSA-44. */
  readonly kind: number;
  /** The 32 bytes that name the owner: the key for Ed25519, the SHA-256 of the key for ML-DSA-44. */
  readonly identity: Uint8Array;
}
