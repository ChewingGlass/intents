import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { useState } from "react";

import type { StartedAction } from "@/command/grammar";
import type { Landed } from "./data";
import {
  type ActionId,
  actionOf,
  type MultisigAccount,
  memberName,
  named,
  type Proposal,
  summary,
  type WalletState,
} from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { Page, waitingOnYou } from "./Shell";

interface Props {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  multisig: MultisigAccount;
}

function startedFor(id: ActionId, multisig: MultisigAccount, proposal: Proposal): StartedAction {
  const action = actionOf(id);
  const slots = { multisig: multisig.name, proposal: String(proposal.index) };
  return { id: `${id}-${multisig.name}-${proposal.index}`, label: action.title, action, slots };
}

/// The wallet page's layout, where every action becomes a proposal. Votes and execution start from
/// the proposals list, and other members vote from their own wallets.
export function MultisigPage(props: Props) {
  const [picked, setPicked] = useState<StartedAction | null>(null);
  const { multisig } = props;

  return (
    <Page
      title={multisig.name}
      description={
        <span className="flex flex-wrap items-center gap-xs">
          Vault 0 <Address value={multisig.vault} className="text-strong" />
        </span>
      }
    >
      <section className="grid grid-cols-1 gap-xs md:grid-cols-3" aria-label="Summary">
        <Card.Root size="sm">
          <Card.Description>Approvals needed</Card.Description>
          <Card.Value>
            {multisig.threshold} of {multisig.members.length}
          </Card.Value>
          <Card.Description>Members vote from their own wallets</Card.Description>
        </Card.Root>
        <Card.Root size="sm">
          <Card.Description>Open proposals</Card.Description>
          <Card.Value>{multisig.proposals.length}</Card.Value>
          <Card.Description>
            {waitingOnYou(multisig, props.wallet.vault) > 0
              ? `${waitingOnYou(multisig, props.wallet.vault)} waiting on you`
              : "Nothing waiting on you"}
          </Card.Description>
        </Card.Root>
        <Card.Root size="sm">
          <Card.Description>In vault 0</Card.Description>
          <Card.Value>
            {multisig.holdings
              .map((h) => `${h.amount.toLocaleString("en-US")} ${h.symbol}`)
              .join(" · ") || "Empty"}
          </Card.Value>
          <Card.Description>Spent only by proposals</Card.Description>
        </Card.Root>
      </section>

      <IntentPanel
        {...props}
        scope={{ kind: "multisig", name: multisig.name }}
        title={`I want ${multisig.name} to…`}
        description={`Each action becomes a proposal. It runs once ${multisig.threshold} of ${multisig.members.length} members approve it.`}
        picked={picked}
        onPick={setPicked}
      />

      <div className="grid grid-cols-1 gap-xl lg:grid-cols-2">
        <Proposals
          {...props}
          busy={picked !== null}
          onAct={(id, p) => setPicked(startedFor(id, multisig, p))}
        />
        <div className="flex min-w-0 flex-col gap-xl">
          <Holdings holdings={multisig.holdings} title="Vault 0" />
          <Members multisig={multisig} wallet={props.wallet} />
        </div>
      </div>
    </Page>
  );
}

function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/// Where a proposal acts: the vault's funds, or the multisig's own settings.
function proposalPlace(proposal: Proposal, name: string, wallet: WalletState): string {
  const { effect } = proposal;
  if (effect.kind === "transfer")
    return `From ${name}'s vault 0 to ${named(effect.recipient, wallet)}`;
  return proposal.stored === "config"
    ? `Changes ${name} once members approve`
    : `Runs from ${name}'s vault 0`;
}

function Proposals(props: {
  multisig: MultisigAccount;
  wallet: WalletState;
  busy: boolean;
  onAct: (id: ActionId, proposal: Proposal) => void;
}) {
  return (
    <section className="flex flex-col gap-xs" aria-labelledby="proposals">
      <h2 id="proposals" className="type-heading-xs text-strong">
        Proposals
      </h2>
      {props.multisig.proposals.length === 0 ? (
        <p className="type-body-sm text-subtle">No proposals yet.</p>
      ) : (
        <List.Root aria-label="Proposals">
          {props.multisig.proposals.map((proposal) => (
            <List.Item key={proposal.index}>
              <List.Content>
                <List.Title className="wrap-anywhere">
                  {capitalized(summary(proposal, props.wallet))}
                </List.Title>
                <List.Description className="wrap-anywhere">
                  {proposalPlace(proposal, props.multisig.name, props.wallet)}
                </List.Description>
              </List.Content>
              <List.End>
                <ProposalStatus proposal={proposal} threshold={props.multisig.threshold} />
                <ProposalAction {...props} proposal={proposal} />
              </List.End>
            </List.Item>
          ))}
        </List.Root>
      )}
    </section>
  );
}

function ProposalStatus({ proposal, threshold }: { proposal: Proposal; threshold: number }) {
  if (proposal.approvals.length >= threshold) return <Badge tone="info">Ready to execute</Badge>;
  return (
    <Badge tone="warning">
      {proposal.approvals.length} of {threshold} approvals
    </Badge>
  );
}

/// What the person can do next. Once they approve, the proposal waits for other members.
function ProposalAction(props: {
  wallet: WalletState;
  multisig: MultisigAccount;
  proposal: Proposal;
  busy: boolean;
  onAct: (id: ActionId, proposal: Proposal) => void;
}) {
  const { proposal } = props;
  const missing = props.multisig.threshold - proposal.approvals.length;
  if (proposal.approvals.includes(props.wallet.vault) && missing > 0) {
    return <span className="type-body-xs text-subtle">Waiting for {missing} more</span>;
  }

  const id: ActionId = missing <= 0 ? "execute" : "approve";
  return (
    <Button size="sm" disabled={props.busy} onClick={() => props.onAct(id, proposal)}>
      {id === "execute" ? "Execute" : "Approve"}
    </Button>
  );
}

function Members({ multisig, wallet }: { multisig: MultisigAccount; wallet: WalletState }) {
  const youFirst = [
    ...multisig.members.filter((member) => member === wallet.vault),
    ...multisig.members.filter((member) => member !== wallet.vault),
  ];

  return (
    <section className="flex flex-col gap-xs" aria-labelledby="members">
      <h2 id="members" className="type-heading-xs text-strong">
        Members
      </h2>
      <List.Root aria-label="Members">
        {youFirst.map((address) => {
          const name = memberName(address, wallet);
          return (
            <List.Item key={address}>
              <List.Media>
                <Avatar.Root
                  size="md"
                  color={address === wallet.vault ? undefined : "sky"}
                  variant="strong"
                  className={address === wallet.vault ? "bg-brand text-on-brand" : undefined}
                >
                  <Avatar.Fallback>{name.slice(0, 1).toUpperCase()}</Avatar.Fallback>
                </Avatar.Root>
              </List.Media>
              <List.Content>
                <List.Title className="wrap-anywhere">{name}</List.Title>
                <List.Description>
                  {name === address ? "Not in your contacts" : <Address value={address} />}
                </List.Description>
              </List.Content>
            </List.Item>
          );
        })}
      </List.Root>
    </section>
  );
}
