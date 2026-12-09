// Where the owner's passkey signs. On devnet the passkey's relying party is the wallet's own host,
// so any script in the wallet's origin can unlock the owner key. A mainnet build must name a
// separate signer origin whose host the wallet's origin cannot use as its relying party.

export type Cluster = "devnet" | "mainnet";

export type SignerOrigin = { kind: "walletOrigin" } | { kind: "separate"; rpId: string };

/// The signer origins that `C` accepts. The type refuses the wallet's own origin on mainnet, so a
/// mainnet build that keeps it fails `tsc`.
export type SignerOriginOf<C extends Cluster> = C extends "mainnet"
  ? Extract<SignerOrigin, { kind: "separate" }>
  : SignerOrigin;

/// The relying party id of the owner's passkey. A page can use an id that is its own host or a
/// parent domain of it, so on mainnet such an id fails, and the page does not start.
export function signerRpId(cluster: Cluster, origin: SignerOrigin, walletHost: string): string {
  const id = origin.kind === "walletOrigin" ? walletHost : origin.rpId;
  const walletCanUse = walletHost === id || walletHost.endsWith(`.${id}`);

  if (cluster === "mainnet" && walletCanUse)
    throw new Error(
      `On mainnet the passkey's relying party ${id} must not be the wallet's host ${walletHost}`
    );

  return id;
}
