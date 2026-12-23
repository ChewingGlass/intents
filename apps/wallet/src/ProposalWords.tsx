// What a proposal does, in the words that the multisig's page, a batch's page and a command's preview
// share.

import { capitalized } from "@intents/command/model/inputs";
import type { ReactElement } from "react";

import type { MultisigAccount, Proposal, ProposalReading, WalletState } from "@/data";
import type { ProposalNaming } from "@/devnet/proposal-names";
import type { NamedProposal } from "@/model/named-proposal";
import { NamedText } from "@/NamedText";
import { type NamedPart, namedParts, nameText, shownName } from "@/names";

/// A display prints an address short, so the intent's addresses and the members say which address
/// a short run is.
export function proposalParts(
  proposal: ProposalNaming,
  multisig: MultisigAccount,
  wallet: WalletState
): NamedPart[] {
  const addresses = proposal.reading.kind === "described" ? proposal.reading.addresses : [];
  const printed = [...addresses, ...multisig.members];
  const parts = namedParts(proposal.description, wallet, multisig.holdings, printed);
  const [first, ...rest] = parts;

  return first?.kind === "text" ? [{ ...first, text: capitalized(first.text) }, ...rest] : parts;
}

/// Why the row cannot say what the proposal does.
export function UnnamedReason({ reading }: { reading: ProposalReading }): ReactElement | null {
  switch (reading.kind) {
    case "described":
      return null;
    case "stale":
      return (
        <p className="type-body-xs text-danger">
          It cannot execute. The builder cannot read its transaction: {reading.reason}.
        </p>
      );
    case "unchecked":
      return (
        <p className="type-body-xs text-danger">
          The wallet cannot show what it does, so you cannot approve or execute it here.
        </p>
      );
    case "unread":
      return <p className="type-body-xs text-danger">Devnet did not answer: {reading.reason}</p>;
  }
}

/// Who approved, who rejected and who voted to cancel the proposal. A cancellation needs as many votes
/// as an approval. A read that reports only the approvals leaves the others out.
export function VotesCast(props: {
  proposal: Proposal;
  multisig: MultisigAccount;
  wallet: WalletState;
}) {
  const { proposal, multisig, wallet } = props;
  const { approvals, voting } = proposal;
  const rejections = voting.kind === "known" ? voting.rejected : [];
  const cancellations = voting.kind === "known" ? voting.cancelled : [];
  const names = (members: string[]) =>
    members
      .map((member) => (member === wallet.vault ? "you" : nameText(shownName(member, wallet))))
      .join(", ");
  const words = [
    ...(approvals.length === 0 ? [] : [`Approved by ${names(approvals)}.`]),
    ...(rejections.length === 0 ? [] : [`Rejected by ${names(rejections)}.`]),
    ...(cancellations.length === 0
      ? []
      : [
          `${cancellations.length} of ${multisig.threshold} votes to cancel, by ${names(cancellations)}.`,
        ]),
  ];

  return words.length === 0 ? null : (
    <p className="type-body-xs text-subtle wrap-anywhere">{words.join(" ")}</p>
  );
}

/// What the proposal does and who voted on it. The text of a rejection or of a cancellation names
/// only its number.
export function ProposalEffect(props: {
  named: NamedProposal;
  multisig: MultisigAccount | null;
  wallet: WalletState;
}) {
  const { multisig, wallet } = props;
  const { index, proposal } = props.named;

  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      <span className="type-body-xs-strong text-subtle">Proposal #{index}</span>
      {proposal === null || multisig === null ? (
        <p className="type-body-xs text-danger">
          The wallet does not list it as an open proposal, so it knows only what the signed text
          says.
        </p>
      ) : (
        <>
          <p className="type-body-sm text-strong wrap-anywhere">
            <NamedText parts={proposalParts(proposal, multisig, wallet)} />
          </p>
          <VotesCast proposal={proposal} multisig={multisig} wallet={wallet} />
          <UnnamedReason reading={proposal.reading} />
        </>
      )}
    </div>
  );
}
