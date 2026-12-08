// The relying party of every vault passkey. A passkey works only under the id it was created with.
// Before mainnet, signing moves to a separate signer origin, and its host replaces the id here.

export type RelyingParty = { id: string; name: string };

export function relyingParty(): RelyingParty {
  return { id: location.hostname, name: "Bunker wallet" };
}
