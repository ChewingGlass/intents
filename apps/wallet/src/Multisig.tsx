import type { CommandContext } from "@intents/command/context";
import { NO_LOOKUPS } from "@intents/command/lookups";
import { heldText } from "@intents/command/model/holdings";
import { NOTHING_OFFERED } from "@intents/command/model/offered";
import type { Placement } from "@intents/command/parse";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { Timeline } from "@solana/ui/timeline";
import { useState } from "react";
import { ActivityList } from "@/Activity";
import { followedRow } from "@/devnet/followed-multisigs";
import { useRentExemption } from "@/devnet/queries";
import { batchProgressWords } from "@/model/batch";
import { draftBatchActions } from "@/model/draft-batch";
import { durationWords } from "@/model/duration";
import {
  fundedVotes,
  GUARD_ACCOUNT_MIN_BYTES,
  solUnits,
  vaultShortfall,
} from "@/model/vault-funding";
import { proposalVotes } from "@/model/votes";
import { NamedText } from "@/NamedText";
import { nameText, shownName } from "@/names";
import { Panel } from "@/Panel";
import { proposalParts, UnnamedReason, VotesCast } from "@/ProposalWords";
import { TOUCH_BUTTON } from "@/touch";
import type { BatchProgress, Landed, MultisigAccount, Proposal, WalletState } from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { NarrowVotes, useProposalButtons, VoteButtonRow } from "./ProposalActions";
import { RowActions, type RowCommands } from "./RowActions";
import { hashOf, Page, waitingOnYou } from "./Shell";

interface Props {
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  multisig: MultisigAccount;
  /** The commands of the vault's own page, where the owner's book changes. */
  commands: RowCommands;
}

/// The wallet page's layout, where every action becomes a proposal. Votes and execution start from
/// the proposals list, and other members vote from their own wallets.
export function MultisigPage(props: Props) {
  const { multisig } = props;
  const [started, setStarted] = useState<Placement | null>(null);
  const context = multisigContext(props.wallet, multisig);

  return (
    <Page
      title={multisig.name}
      actions={
        <RowActions row={followedRow(multisig)} commands={props.commands} hintLabel={false} />
      }
      description={<MultisigDescription {...props} />}
    >
      <MultisigSummary multisig={multisig} wallet={props.wallet} />

      <IntentPanel {...props} scope={context.scope} started={started} />

      <div className="grid grid-cols-1 gap-xl lg:grid-cols-2">
        <Proposals multisig={multisig} context={context} onStart={setStarted} />
        <div className="flex min-w-0 flex-col gap-xl">
          <Holdings holdings={multisig.holdings} title="Vault" />
          <ActivityList
            vault={multisig.vault}
            activity={[]}
            wallet={{ ...props.wallet, holdings: [...multisig.holdings, ...props.wallet.holdings] }}
            emptyText="No transactions yet."
          />
        </div>
      </div>
    </Page>
  );
}

/// The command context of the multisig's own commands.
function multisigContext(
  wallet: WalletState,
  multisig: MultisigAccount
): CommandContext<WalletState> {
  return {
    wallet,
    offered: wallet.offered ?? NOTHING_OFFERED,
    scope: { kind: "multisig", name: multisig.name },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };
}

/// The multisig's vault, as the owner's book names it, and the approvals that a proposal needs.
function MultisigDescription(props: Props) {
  const { multisig } = props;
  const vaultName = props.wallet.book.find((entry) => entry.address === multisig.vault)?.name;
  const vaultRow = { kind: "address" as const, address: multisig.vault, name: vaultName ?? null };

  return (
    <span className="flex flex-col gap-2xs">
      <span className="flex flex-wrap items-center gap-xs">
        Vault {vaultName !== undefined && <span className="text-strong">{vaultName}</span>}
        <Address value={multisig.vault} className="text-strong" />
        <RowActions row={vaultRow} commands={props.commands} hintLabel={vaultName === undefined} />
      </span>
      <span className="flex flex-wrap items-center gap-xs">
        Multisig account <Address value={multisig.address} /> cannot receive funds. Members use this
        address to add the multisig to their wallets.
      </span>
      <span>
        Each action becomes a proposal. It can run once {votersNeeded(multisig)} approve it
        {multisig.timeLockSeconds === 0
          ? "."
          : ` and ${durationWords(multisig.timeLockSeconds)} pass.`}
      </span>
      {!multisig.members.includes(props.wallet.vault) && (
        <span className="text-danger">
          This bunker is not a member, so it cannot propose, vote or execute here.
        </span>
      )}
    </span>
  );
}

/// Only a member with the vote permission counts toward the threshold.
function votersNeeded({ threshold, voters, members }: MultisigAccount): string {
  const who = voters.length === members.length ? "members" : "voting members";
  return `${threshold} of ${voters.length} ${who}`;
}

function MultisigSummary(props: { multisig: MultisigAccount; wallet: WalletState }) {
  const { multisig } = props;
  const waiting = waitingOnYou(multisig, props.wallet.vault);

  return (
    <section className="grid grid-cols-1 gap-xs md:grid-cols-3" aria-label="Summary">
      <Panel size="sm">
        <Card.Description>Approvals needed</Card.Description>
        <Card.Value>
          {multisig.threshold} of {multisig.voters.length}
        </Card.Value>
        <Members multisig={multisig} wallet={props.wallet} />
      </Panel>
      <Panel size="sm">
        <Card.Description>Open proposals</Card.Description>
        <Card.Value>{multisig.proposals.length}</Card.Value>
        <Card.Description>
          {waiting > 0 ? `${waiting} waiting on you` : "Nothing waiting on you"}
        </Card.Description>
      </Panel>
      <Panel size="sm">
        <Card.Description>In the vault</Card.Description>
        <Card.Value>
          {multisig.holdings.map((h) => `${heldText(h)} ${h.symbol}`).join(" · ") || "Empty"}
        </Card.Value>
        <Card.Description>Spent only by proposals</Card.Description>
      </Panel>
    </section>
  );
}

interface ProposalProps {
  multisig: MultisigAccount;
  /** The multisig's own commands, which a vote starts in its bar. */
  context: CommandContext<WalletState>;
  onStart: (placement: Placement) => void;
}

function Proposals(props: ProposalProps) {
  return (
    <section className="flex flex-col gap-xs" aria-labelledby="proposals">
      <h2 id="proposals" className="type-heading-xs text-strong">
        Proposals
      </h2>
      {props.multisig.proposals.length === 0 ? (
        <p className="type-body-sm text-subtle">No open proposals.</p>
      ) : (
        <Timeline.Root line aria-label="Proposals">
          {props.multisig.proposals.map((proposal) =>
            proposal.batch === null ? (
              <ProposalRow key={proposal.index} {...props} proposal={proposal} />
            ) : (
              <BatchRow
                key={proposal.index}
                {...props}
                proposal={proposal}
                batch={proposal.batch}
              />
            )
          )}
        </Timeline.Root>
      )}
      {props.multisig.firstListedIndex !== "1" && (
        <p className="type-body-sm text-subtle">
          Proposals before #{props.multisig.firstListedIndex} are not listed. One of them can still
          be open.
        </p>
      )}
    </section>
  );
}

/// The description names each address as the vault's book does, and wraps at any width.
function ProposalRow(props: ProposalProps & { proposal: Proposal }) {
  const { proposal, multisig, context } = props;
  const offered = useProposalButtons(proposal, multisig, context);
  const guardRent = useRentExemption(GUARD_ACCOUNT_MIN_BYTES).data;

  const shortfall =
    guardRent === undefined ? null : vaultShortfall(solUnits(multisig.holdings), guardRent, 0n);
  const votes = proposalVotes(proposal, multisig, context.wallet.vault);
  const { buttons, refusal } = fundedVotes(offered, votes, shortfall);

  return (
    <Timeline.Item status="current">
      <Timeline.Indicator />
      <Timeline.Content>
        <Timeline.Title className="wrap-anywhere">
          #{proposal.index} <NamedText parts={proposalParts(proposal, multisig, context.wallet)} />
        </Timeline.Title>
        <Timeline.Description className="wrap-anywhere">
          <Address value={proposal.transaction} />
        </Timeline.Description>
        <VotesCast proposal={proposal} multisig={multisig} wallet={context.wallet} />
        <UnnamedReason reading={proposal.reading} />
        <VoteButtonRow buttons={buttons} onStart={props.onStart} />
        {refusal !== null && <p className="type-body-xs text-danger">{refusal}</p>}
      </Timeline.Content>
      <div className="flex shrink-0 flex-col items-end gap-2xs">
        <ProposalStatus proposal={proposal} threshold={multisig.threshold} />
        <NarrowVotes buttons={buttons} onStart={props.onStart} />
      </div>
    </Timeline.Item>
  );
}

/// A batch takes its votes on its own page, which shows every transaction.
function BatchRow(props: ProposalProps & { proposal: Proposal; batch: BatchProgress }) {
  const { proposal, multisig, batch, context } = props;
  const drafting = draftBatchActions(proposal, multisig, context);
  const href = hashOf({ page: "batch", address: multisig.address, index: proposal.index });

  return (
    <Timeline.Item status="current">
      <Timeline.Indicator />
      <Timeline.Content>
        <Timeline.Title className="wrap-anywhere">
          #{proposal.index} <NamedText parts={proposalParts(proposal, multisig, context.wallet)} />
        </Timeline.Title>
        <Timeline.Description>{batchProgressWords(proposal.status, batch)}</Timeline.Description>
        <VotesCast proposal={proposal} multisig={multisig} wallet={context.wallet} />
        <UnnamedReason reading={proposal.reading} />
        <div className="flex flex-wrap gap-2xs">
          <Button
            size="xs"
            variant="secondary"
            className={TOUCH_BUTTON}
            render={<a href={href} />}
            nativeButton={false}
          >
            {proposal.status === "draft" ? "Show batch" : "Open batch"}
          </Button>
          {drafting.map(({ label, placement }) => (
            <Button
              key={label}
              size="xs"
              variant="secondary"
              className={TOUCH_BUTTON}
              onClick={() => props.onStart(placement)}
            >
              {label}
            </Button>
          ))}
        </div>
      </Timeline.Content>
      <ProposalStatus proposal={proposal} threshold={multisig.threshold} />
    </Timeline.Item>
  );
}

export function ProposalStatus({ proposal, threshold }: { proposal: Proposal; threshold: number }) {
  if (proposal.reading.kind === "stale") return <Badge tone="danger">Cannot execute</Badge>;

  if (proposal.status === "unknown") return <Badge tone="danger">Unknown status</Badge>;

  if (proposal.status === "draft") return <Badge tone="neutral">Draft</Badge>;

  if (proposal.status === "approved") {
    const { voting } = proposal;
    const label =
      voting.kind === "unknown"
        ? "Approved"
        : voting.executable
          ? "Ready to execute"
          : "Time locked";

    return <Badge tone="info">{label}</Badge>;
  }

  return (
    <Badge tone="warning">
      {proposal.approvals.length} of {threshold} approvals
    </Badge>
  );
}

/// The member's limits, for a member that cannot both vote and execute.
function MissingPermissions(props: { multisig: MultisigAccount; member: string }) {
  const { voters, executors } = props.multisig;
  const missing = [
    ...(voters.includes(props.member) ? [] : ["vote"]),
    ...(executors.includes(props.member) ? [] : ["execute"]),
  ];

  return missing.length === 0 ? null : (
    <List.Description>Cannot {missing.join(" or ")}</List.Description>
  );
}

function Members({ multisig, wallet }: { multisig: MultisigAccount; wallet: WalletState }) {
  return (
    <List.Root aria-label="Members">
      {multisig.members.map((address) => {
        const name = shownName(address, wallet);
        const booked = name.kind === "book";
        return (
          <List.Item key={address}>
            <List.Media>
              <Avatar.Root size="sm" color="sky" variant="strong">
                <Avatar.Fallback>{nameText(name).slice(0, 1).toUpperCase()}</Avatar.Fallback>
              </Avatar.Root>
            </List.Media>
            <List.Content>
              <List.Title className="wrap-anywhere">
                {booked ? nameText(name) : <Address value={address} />}
              </List.Title>
              <List.Description>
                {booked ? <Address value={address} size="xs" /> : "Not in your contacts"}
              </List.Description>
              <MissingPermissions multisig={multisig} member={address} />
            </List.Content>
          </List.Item>
        );
      })}
    </List.Root>
  );
}
