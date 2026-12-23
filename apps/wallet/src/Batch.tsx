// The page of one open batch: every stored transaction, and the member's next signature on it.

import type { Offered } from "@intents/command/model/offered";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { useQueries, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { Landed, MultisigAccount, WalletState } from "@/data";
import { landBatchAction, planBatchAction } from "@/devnet/batch-actions";
import { type BatchAddress, readBatchTransaction } from "@/devnet/batch-transactions";
import type { ProposalNaming } from "@/devnet/proposal-names";
import { MULTISIGS_KEY, useRentExemption } from "@/devnet/queries";
import { useSession } from "@/devnet/session-context";
import { ProposalStatus } from "@/Multisig";
import {
  type BatchAction,
  type BatchProposal,
  type BatchTransaction,
  batchActions,
  batchProgressWords,
  withheldReason,
} from "@/model/batch";
import {
  executeRefusal,
  GUARD_ACCOUNT_MIN_BYTES,
  solUnits,
  vaultShortfall,
} from "@/model/vault-funding";
import { NamedText } from "@/NamedText";
import { Panel } from "@/Panel";
import { proposalParts, UnnamedReason, VotesCast } from "@/ProposalWords";
import { hashOf, Page } from "@/Shell";
import { TextReview } from "@/TextReview";

interface Props {
  wallet: WalletState;
  multisig: MultisigAccount;
  index: string;
  onLanded: (landed: Landed) => void;
}

/// The last landed step stays on the page after it closes the batch.
export function BatchPage(props: Props) {
  const { multisig, index } = props;
  const [lastLanded, setLastLanded] = useState<string | null>(null);
  const proposal = multisig.proposals.find((open) => open.index === index);
  const batch = proposal?.batch ?? null;

  return (
    <Page
      title={`Batch #${index}`}
      description={
        <a href={hashOf({ page: "multisig", address: multisig.address })}>{multisig.name}</a>
      }
    >
      {lastLanded !== null && (
        <p role="status" className="type-body-sm text-strong">
          {lastLanded}.
        </p>
      )}
      {proposal === undefined || batch === null ? (
        <p className="type-body-sm text-subtle">
          The multisig has no open batch #{index}. A batch closes when all of it runs, or when the
          members reject or cancel it.
        </p>
      ) : (
        <OpenBatch
          {...props}
          proposal={{ ...proposal, batch }}
          onLanded={(landed) => {
            setLastLanded(landed.activity.title);
            props.onLanded(landed);
          }}
        />
      )}
    </Page>
  );
}

interface NamedTransaction extends BatchTransaction {
  naming: ProposalNaming | null;
}

const TRANSACTIONS_KEY = "batch-transaction";

/// A transaction of an open batch never changes, so only one that did not read is read again.
function useBatchTransactions(
  batch: BatchAddress,
  size: number,
  offered: Offered | null
): NamedTransaction[] {
  const numbers = Array.from({ length: size }, (_, at) => at + 1);

  return useQueries({
    queries: numbers.map((number) => ({
      queryKey: [TRANSACTIONS_KEY, batch.multisig, batch.index, number],
      queryFn: () => readBatchTransaction(batch, number, offered),
      enabled: offered !== null,
      staleTime: Number.POSITIVE_INFINITY,
      retry: false,
    })),
    combine: (reads) =>
      reads.map(({ data }, at) => ({
        number: at + 1,
        naming: data ?? null,
        reading: data?.reading ?? null,
      })),
  });
}

function OpenBatch(props: Props & { proposal: BatchProposal }) {
  const { multisig, proposal, wallet } = props;
  const queryClient = useQueryClient();
  const transactions = useBatchTransactions(
    { multisig: multisig.address, index: proposal.index },
    proposal.batch.size,
    wallet.offered
  );
  const unread = transactions.some(({ reading }) => reading?.kind === "unread");

  return (
    <>
      <Panel size="sm" className="min-w-0">
        <div className="flex flex-wrap items-center gap-2xs">
          <Card.Title>
            <NamedText parts={proposalParts(proposal, multisig, wallet)} />
          </Card.Title>
          <ProposalStatus proposal={proposal} threshold={multisig.threshold} />
        </div>
        <Card.Description>{batchProgressWords(proposal.status, proposal.batch)}</Card.Description>
        <VotesCast proposal={proposal} multisig={multisig} wallet={wallet} />
        <UnnamedReason reading={proposal.reading} />
        <BatchSteps {...props} transactions={transactions} />
      </Panel>

      <section className="flex min-w-0 flex-col gap-xs" aria-labelledby="batch-transactions">
        <h2 id="batch-transactions" className="type-heading-xs text-strong">
          Transactions
        </h2>
        <List.Root aria-label="Transactions">
          {transactions.map((transaction) => (
            <TransactionRow key={transaction.number} {...props} transaction={transaction} />
          ))}
        </List.Root>
        {unread && (
          <Button
            className="self-start"
            size="sm"
            variant="secondary"
            onClick={() => void queryClient.invalidateQueries({ queryKey: [TRANSACTIONS_KEY] })}
          >
            Read again
          </Button>
        )}
      </section>
    </>
  );
}

function TransactionRow(props: Props & { proposal: BatchProposal; transaction: NamedTransaction }) {
  const { naming, number } = props.transaction;

  return (
    <List.Item>
      <span className="flex min-w-0 flex-1 flex-col gap-3xs wrap-anywhere type-body-sm">
        <span>
          {number}.{" "}
          {naming === null ? (
            "Reading it from devnet…"
          ) : (
            <NamedText parts={proposalParts(naming, props.multisig, props.wallet)} />
          )}
        </span>
        {naming !== null && <UnnamedReason reading={naming.reading} />}
      </span>
      <TransactionBadge proposal={props.proposal} number={number} />
    </List.Item>
  );
}

function TransactionBadge({ proposal, number }: { proposal: BatchProposal; number: number }) {
  const { reviewed, nextExecution } = proposal.batch;
  if (proposal.status === "approved") {
    if (nextExecution === null || number < nextExecution)
      return <Badge tone="success">Executed</Badge>;

    return number === nextExecution ? <Badge tone="info">Runs next</Badge> : null;
  }

  return reviewed !== null && number <= reviewed ? (
    <Badge tone="neutral">Recorded as reviewed</Badge>
  ) : null;
}

const ACTION_LABEL: Record<BatchAction, string> = {
  approve: "Approve",
  reject: "Reject",
  execute: "Execute",
  cancel: "Cancel batch",
  closeReview: "Start the review again",
};

/// The progress that the open action continues from. The next text belongs to it.
function stepsDone(action: BatchAction, batch: BatchProposal["batch"]): number {
  switch (action) {
    case "approve":
      return batch.reviewed ?? 0;
    case "execute":
      return batch.nextExecution === null ? batch.size : batch.nextExecution - 1;
    case "reject":
    case "cancel":
    case "closeReview":
      return 0;
    default:
      return action satisfies never;
  }
}

/// A step that lands before the page reads devnet again still moves the panel to the next text.
interface OpenAction {
  action: BatchAction;
  landedUpTo: number;
}

function BatchSteps(
  props: Props & { proposal: BatchProposal; transactions: readonly BatchTransaction[] }
) {
  const { multisig, proposal, transactions, wallet } = props;
  const [open, setOpen] = useState<OpenAction | null>(null);
  const guardRent = useRentExemption(GUARD_ACCOUNT_MIN_BYTES).data;

  const shortfall =
    guardRent === undefined ? null : vaultShortfall(solUnits(multisig.holdings), guardRent, 0n);
  const allowed = batchActions(proposal, multisig, wallet.vault, transactions);
  const unfunded = shortfall !== null && allowed.includes("execute");
  const actions = allowed.filter((action) => action !== "execute" || !unfunded);
  const withheld = withheldReason(proposal, multisig, wallet.vault, transactions);

  if (open !== null && actions.includes(open.action))
    return (
      <StepReview
        {...props}
        action={open.action}
        done={Math.max(open.landedUpTo, stepsDone(open.action, proposal.batch))}
        onContinue={(landedUpTo) => setOpen({ action: open.action, landedUpTo })}
        onClose={() => setOpen(null)}
      />
    );

  return (
    <>
      {withheld !== null && <Card.Description>{withheld}</Card.Description>}
      {unfunded && <p className="type-body-xs text-danger">{executeRefusal(shortfall)}</p>}
      <div className="flex flex-wrap gap-2xs">
        {actions.map((action) => (
          <Button
            key={action}
            size="sm"
            variant={action === "approve" || action === "execute" ? "primary" : "secondary"}
            onClick={() => setOpen({ action, landedUpTo: 0 })}
          >
            {ACTION_LABEL[action]}
          </Button>
        ))}
      </div>
    </>
  );
}

function StepReview(
  props: Props & {
    proposal: BatchProposal;
    action: BatchAction;
    done: number;
    onContinue: (landedUpTo: number) => void;
    onClose: () => void;
  }
) {
  const { action, done } = props;
  const session = useSession();
  const queryClient = useQueryClient();
  const batch = { multisig: props.multisig.address, index: props.proposal.index };

  return (
    <TextReview
      key={done}
      queryKey={["batch-review", session.wallet.vault, batch.multisig, batch.index, action, done]}
      plan={() => {
        // The plan reads devnet again, so the page shows the same progress.
        void queryClient.invalidateQueries({ queryKey: MULTISIGS_KEY });
        return planBatchAction(action, batch, session);
      }}
      land={(planned) => landBatchAction(session, planned)}
      refusedLead="The next step cannot run: "
      failedLead="The step failed: "
      onCancel={props.onClose}
      onLanded={(landed, text) => {
        props.onLanded(landed);
        if (text.continuesAfter === null) props.onClose();
        else props.onContinue(text.continuesAfter);
      }}
    />
  );
}
