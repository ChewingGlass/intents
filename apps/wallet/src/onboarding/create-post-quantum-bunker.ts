import type { MlDsa44Signer } from "@sdp/owner-keys/signers/ml-dsa-44";

/// The result of opening a bunker for a post-quantum owner. Only one outcome exists until the
/// bunker program accepts `register_key` and an owner kind.
export type PostQuantumBunkerResult = { kind: "not-available" };

/// Registers the signer's key with the bunker program and opens a bunker that it owns.
export async function createPostQuantumBunker(
  _signer: MlDsa44Signer
): Promise<PostQuantumBunkerResult> {
  return { kind: "not-available" };
}
