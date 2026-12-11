import { RiErrorWarningFill } from "@remixicon/react";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useMutation, useQuery } from "@tanstack/react-query";
import type { UiWallet } from "@wallet-standard/ui";
import { useSyncExternalStore } from "react";
import { describeUnknown, fail } from "@/devnet/errors";
import { OWNER_KIND_NAMES, type OwnerSigner } from "@/devnet/owner";
import { SIGN_OWNER_TEXT } from "@/devnet/owner-text-wallet";
import type { OwnerProposal } from "@/devnet/proposal-link";
import {
  acceptProposal,
  connectAsNewOwner,
  proposalStanding,
  signRotationTestMessage,
  walletAsNewOwner,
} from "@/devnet/rotation";
import type { Session } from "@/devnet/session";
import { walletClient } from "@/devnet/wallets";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

/// The page that a link to an accept opens, on any device. The wallet of the proposed key signs a
/// test message, then accepts. The page then connects as the new owner.
export function AcceptOwnerPage(props: {
  proposal: OwnerProposal;
  onAccepted: (session: Session) => void;
}) {
  return (
    <Page title="Accept the bunker" description="The current owner proposed this key as its owner.">
      <AcceptPanel proposal={props.proposal} signer={null} onAccepted={props.onAccepted} />
    </Page>
  );
}

/// The accept of `proposal`. With no `signer`, the person picks the wallet that holds the proposed
/// key, and it signs a test message first.
export function AcceptPanel(props: {
  proposal: OwnerProposal;
  signer: OwnerSigner | null;
  onAccepted: (session: Session) => void;
}) {
  const { proposal } = props;
  const standing = useQuery({
    queryKey: [
      "owner-proposal",
      proposal.bunker,
      proposal.owner.address,
      String(proposal.expiresAt),
    ],
    queryFn: () => proposalStanding(proposal),
  });
  const picking = useMutation({
    mutationFn: async (wallet: UiWallet) => {
      const signer = await walletAsNewOwner(wallet);
      if (signer.address !== proposal.owner.address)
        fail({ kind: "wallet", reason: `${wallet.name} holds another key than the proposed one.` });

      await signRotationTestMessage(signer);
      return signer;
    },
  });
  const signer = props.signer ?? picking.data ?? null;
  const accepting = useMutation({
    mutationFn: async (accepting: OwnerSigner) => {
      await acceptProposal(proposal, accepting);

      return connectAsNewOwner(proposal, accepting);
    },
    onSuccess: props.onAccepted,
  });
  const expires = new Date(Number(proposal.expiresAt) * 1000).toUTCString();

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Accept with the new key</Card.Title>
      <Card.Description>
        The {OWNER_KIND_NAMES[proposal.owner.kind]} key below accepts the bunker until {expires}.
        The bunker lists itself under the key only after this accept.
        {proposal.owner.kind === OWNER_ED25519
          ? " The wallet signs the accept and pays its fee."
          : " The key signs the accept text, and the relay pays the fee."}
      </Card.Description>
      <Address value={proposal.owner.address} variant="field" />
      {standing.data?.kind === "expired" && (
        <Failure
          title="The proposal has expired"
          error="The current owner proposes the key again."
        />
      )}
      {standing.data?.kind === "notStored" && (
        <Failure
          title="The bunker holds no such proposal"
          error="Another admin change, a cancel or an accept replaced it."
        />
      )}
      {standing.isError && <Failure title="The bunker did not load" error={standing.error} />}
      {signer === null ? (
        <WalletChoice proposal={proposal} picking={picking} />
      ) : (
        <Button
          className="self-start"
          loading={accepting.isPending}
          disabled={standing.data?.kind !== "pending"}
          onClick={() => accepting.mutate(signer)}
        >
          Accept the bunker
        </Button>
      )}
      {picking.isError && <Failure title="The wallet did not sign" error={picking.error} />}
      {accepting.isError && (
        <TransactionFailure error={accepting.error} lead="The accept failed: " />
      )}
    </Card.Root>
  );
}

/// The wallets that can hold the proposed key: a Solana wallet that signs its own transactions for
/// an Ed25519 key, or a post-quantum key of this browser for an ML-DSA-44 key.
function WalletChoice(props: {
  proposal: OwnerProposal;
  picking: { isPending: boolean; variables?: UiWallet; mutate: (wallet: UiWallet) => void };
}) {
  const state = useSyncExternalStore(walletClient.wallet.subscribe, walletClient.wallet.getState);
  const feature =
    props.proposal.owner.kind === OWNER_ED25519 ? "solana:signTransaction" : SIGN_OWNER_TEXT;
  const wallets = state.wallets.filter((wallet) => wallet.features.includes(feature));

  return (
    <div className="flex flex-col gap-xs">
      {wallets.length === 0 && (
        <p className="type-body-sm text-subtle">No wallet in this browser can hold this key.</p>
      )}
      <div className="flex flex-wrap gap-xs">
        {wallets.map((wallet) => (
          <Button
            key={wallet.name}
            variant="secondary"
            loading={props.picking.isPending && props.picking.variables?.name === wallet.name}
            disabled={props.picking.isPending}
            onClick={() => props.picking.mutate(wallet)}
          >
            <img src={wallet.icon} alt="" className="size-icon-md rounded-sm" />
            {wallet.name}
          </Button>
        ))}
      </div>
    </div>
  );
}

function Failure(props: { title: string; error: unknown }) {
  return (
    <Alert.Root tone="danger">
      <RiErrorWarningFill aria-hidden />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Alert.Title>{props.title}</Alert.Title>
        <Alert.Description>{describeUnknown(props.error)}</Alert.Description>
      </div>
    </Alert.Root>
  );
}
