import { base58 } from "@sdp/intents-client/encoding";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { describe, expect, it, vi } from "vitest";
import { proposalOfQuery } from "@/devnet/proposal-link";
import { acceptLink, acceptText, proposalCommitment } from "@/devnet/rotation";

vi.mock("@/devnet/bunker", () => ({ servedBunker: vi.fn() }));
vi.mock("@/devnet/wallets", () => ({ connectWallet: vi.fn(), walletClient: {} }));
vi.mock("@/devnet/config", () => ({ service: {} }));

const hex = (bytes: Uint8Array) =>
  [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");

const PROPOSAL = {
  vault: base58(new Uint8Array(32).fill(4)),
  bunker: base58(new Uint8Array(32).fill(5)),
  owner: { address: base58(new Uint8Array(32).fill(6)), kind: OWNER_ML_DSA_44 },
  expiresAt: 1_000n,
} as const;

describe("owner rotation", () => {
  it("commits to the proposal as the bunker does", async () => {
    const commitment = await proposalCommitment(PROPOSAL, new Uint8Array(32).fill(7));

    // biome-ignore lint/security/noSecrets: a public hash that sdp-intents-bunker-text pins too.
    const expected = "b7206ee63834715ec8a8eab0302b43ee9cf83bfa5544496fd747e686ed706207";
    expect(hex(commitment)).toBe(expected);
  });

  it("names the bunker, the network and the commitment in the accept text", () => {
    expect(acceptText(PROPOSAL.bunker, new Uint8Array(32))).toBe(
      `accept ownership of bunker ${PROPOSAL.bunker}\n\nNetwork: Devnet\nProposal: 11111111111111111111111111111111`
    );
  });

  it("reads back the proposal that its link names, and refuses a malformed one", () => {
    const link = new URL(acceptLink(PROPOSAL, "https://wallet.example/#rotation"));
    const query = link.hash.replace("#accept?", "");

    expect(proposalOfQuery(query)).toEqual(PROPOSAL);
    expect(proposalOfQuery(query.replace("kind=1", "kind=2"))).toBeNull();
    expect(proposalOfQuery(query.replace("expires=1000", "expires=-1"))).toBeNull();
    expect(proposalOfQuery(query.replace(`owner=${PROPOSAL.owner.address}`, "owner=x"))).toBeNull();
  });
});
