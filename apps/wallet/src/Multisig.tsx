import { Address } from "@solana/ui/address";
import { Avatar } from "@solana/ui/avatar";
import { Badge } from "@solana/ui/badge";
import { List } from "@solana/ui/list";

import type { Landed } from "./data";
import { type MultisigAccount, memberName, type Proposal, type WalletState } from "./data";
import { Holdings } from "./Holdings";
import { IntentPanel } from "./Intent";
import { Page, waitingOnYou } from "./Shell";

interface Props {
  developer: boolean;
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  multisig: MultisigAccount;
}

/// The wallet page's layout, where every action becomes a proposal. Votes and execution start from
/// the proposals list, and other members vote from their own wallets.
export function MultisigPage(props: Props) {
  const { multisig } = props;
  const waiting = waitingOnYou(multisig, props.wallet.vault);

  return (
    <Page
      title={multisig.name}
      description={
        <span className="flex flex-wrap items-center gap-x-2">
          Vault <Address value={multisig.vault} className="text-bk-ink" />
          <span>
            · Each action becomes a proposal. It runs once {multisig.threshold} of{" "}
            {multisig.members.length} members approve it.
          </span>
        </span>
      }
    >
      <section aria-label="Summary" className="flex flex-wrap gap-3">
        <Summary
          label="Approvals needed"
          value={`${multisig.threshold} of ${multisig.members.length}`}
        />
        <Summary
          label="Open proposals"
          value={`${multisig.proposals.length}${waiting > 0 ? ` · ${waiting} waiting on you` : ""}`}
        />
        <Summary
          label="In the vault"
          value={
            multisig.holdings
              .map((h) => `${h.amount.toLocaleString("en-US")} ${h.symbol}`)
              .join(" · ") || "Empty"
          }
        />
      </section>

      <IntentPanel {...props} scope={{ kind: "multisig", name: multisig.name }} />

      <div className="grid grid-cols-[repeat(auto-fit,minmax(300px,1fr))] gap-6 max-[600px]:grid-cols-1">
        <section aria-label="Proposals" className={CARD}>
          <Proposals {...props} />
        </section>
        <section aria-label="Vault" className={CARD}>
          <Holdings holdings={multisig.holdings} title="Vault" />
          <Members multisig={multisig} wallet={props.wallet} />
        </section>
      </div>
    </Page>
  );
}

const CARD = "flex min-w-0 flex-col gap-1 rounded-[16px] border border-bk-line bg-bk-surface p-5";

function Summary(props: { label: string; value: string }) {
  return (
    <div className="flex min-w-[132px] flex-col gap-0.5 rounded-[12px] border border-bk-line bg-bk-surface px-4 py-3">
      <span className="text-[13px] text-bk-subtle">{props.label}</span>
      <span className="text-[18px] font-bold">{props.value}</span>
    </div>
  );
}

function capitalized(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function Proposals(props: { multisig: MultisigAccount; wallet: WalletState }) {
  return (
    <>
      <h2 id="proposals" className="bk-heading mb-2">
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
    </>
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
    <>
      <h2 id="members" className="bk-heading mt-4 mb-2">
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
    </>
  );
}
