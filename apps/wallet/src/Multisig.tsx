import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";

import { followedRow } from "@/devnet/followed-multisigs";
import type { Landed } from "./data";
import { type MultisigAccount, memberName, type Proposal, type WalletState } from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { RowActions, type RowCommands } from "./RowActions";
import { Page, waitingOnYou } from "./Shell";

interface Props {
  developer: boolean;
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
  const vaultName = props.wallet.book.find((entry) => entry.address === multisig.vault)?.name;
  const vaultRow = { kind: "address" as const, address: multisig.vault, name: vaultName ?? null };

  return (
    <Page
      title={multisig.name}
      actions={
        <RowActions row={followedRow(multisig)} commands={props.commands} hintLabel={false} />
      }
      description={
        <span className="flex flex-col gap-2xs">
          <span className="flex flex-wrap items-center gap-xs">
            Vault {vaultName !== undefined && <span className="text-strong">{vaultName}</span>}
            <Address value={multisig.vault} className="text-strong" />
            <RowActions
              row={vaultRow}
              commands={props.commands}
              hintLabel={vaultName === undefined}
            />
          </span>
          <span>
            Each action becomes a proposal. It runs once {multisig.threshold} of{" "}
            {multisig.members.length} members approve it.
          </span>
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
          <Card.Description>In the vault</Card.Description>
          <Card.Value>
            {multisig.holdings
              .map((h) => `${h.amount.toLocaleString("en-US")} ${h.symbol}`)
              .join(" · ") || "Empty"}
          </Card.Value>
          <Card.Description>Spent only by proposals</Card.Description>
        </Card.Root>
      </section>

      <IntentPanel {...props} scope={{ kind: "multisig", name: multisig.name }} />

      <div className="grid grid-cols-1 gap-xl lg:grid-cols-2">
        <Proposals {...props} />
        <div className="flex min-w-0 flex-col gap-xl">
          <Holdings holdings={multisig.holdings} title="Vault" />
          <Members multisig={multisig} wallet={props.wallet} />
        </div>
      </div>
    </Page>
  );
}

function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function Proposals(props: { multisig: MultisigAccount; wallet: WalletState }) {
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
                  #{proposal.index} {capitalized(proposal.description)}
                </List.Title>
                <List.Description className="wrap-anywhere">
                  <Address value={proposal.transaction} />
                </List.Description>
              </List.Content>
              <List.End>
                <ProposalStatus proposal={proposal} threshold={props.multisig.threshold} />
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
                <List.Title className="wrap-anywhere">
                  {name === address ? <Address value={address} /> : name}
                </List.Title>
                <List.Description>
                  {name === address ? (
                    "Not in your contacts"
                  ) : (
                    <Address value={address} size="xs" />
                  )}
                </List.Description>
              </List.Content>
            </List.Item>
          );
        })}
      </List.Root>
    </section>
  );
}
