// What a proposal does, in the words that the multisig's page, a batch's page and a command's preview
// share.

import { capitalized } from "@intents/command/model/inputs";
import type { ReactElement } from "react";

import type { MultisigAccount, Proposal, ProposalReading, WalletState } from "@/data";
import type { ProposalNaming } from "@/devnet/proposal-names";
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
    case "unread":
      return <p className="type-body-xs text-danger">Devnet did not answer: {reading.reason}</p>;
  }
}

/// Who approved and who rejected the proposal. A read that reports no rejections leaves them out.
export function VotesCast(props: { proposal: Proposal; wallet: WalletState }) {
  const { proposal, wallet } = props;
  const { approvals, voting } = proposal;
  const rejections = voting.kind === "known" ? voting.rejected : [];
  const names = (members: string[]) =>
    members
      .map((member) => (member === wallet.vault ? "you" : nameText(shownName(member, wallet))))
      .join(", ");
  const words = [
    ...(approvals.length === 0 ? [] : [`Approved by ${names(approvals)}.`]),
    ...(rejections.length === 0 ? [] : [`Rejected by ${names(rejections)}.`]),
  ];

  return words.length === 0 ? null : (
    <p className="type-body-xs text-subtle wrap-anywhere">{words.join(" ")}</p>
  );
}

/// What the proposal does that a vote or an execution names only by its number.
export function ProposalEffect(props: {
  proposal: Proposal;
  multisig: MultisigAccount;
  wallet: WalletState;
}) {
  const { proposal, multisig, wallet } = props;

  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      <span className="type-body-xs-strong text-subtle">Proposal #{proposal.index}</span>
      <p className="type-body-sm text-strong wrap-anywhere">
        <NamedText parts={proposalParts(proposal, multisig, wallet)} />
      </p>
      <VotesCast proposal={proposal} wallet={wallet} />
      <UnnamedReason reading={proposal.reading} />
    </div>
  );
}
