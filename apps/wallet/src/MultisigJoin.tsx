import { actionsIn } from "@sdp/intents-command/model/actions";
import { isAddress, short } from "@sdp/intents-command/model/addresses";
import { commandAt } from "@sdp/intents-command/parse";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useMutation } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { labelRow } from "@/devnet/book-label";
import { describeUnknown } from "@/devnet/errors";
import { followedRow } from "@/devnet/followed-multisigs";
import { useLane } from "@/devnet/lanes";
import { findMultisig, type MultisigReading } from "@/devnet/multisig-reading";
import { useSession } from "@/devnet/session-context";
import { nameText, shownName } from "@/names";

import type { Landed, WalletState } from "./data";
import type { RowCommands } from "./RowActions";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

interface Props {
  wallet: WalletState;
  /** The commands of the vault's own page, which label the multisig in the owner's book. */
  commands: RowCommands;
  /** A multisig to find at once, such as one that the vault just created. */
  address?: string;
  /** Resolves once the page shows the multisig that the label follows. */
  onAdd: (multisig: MultisigReading, landed: Landed) => Promise<void>;
}

const MULTISIG_CREATE = "chewing.glass/multisig.create";

/// Joining a multisig needs nothing from the wallet: a member adds the vault's address to theirs.
export function JoinMultisig(props: Props) {
  return (
    <Page
      title="Add a multisig"
      description="Share a vault with others. Nothing leaves it until enough members approve."
    >
      <div className="grid grid-cols-1 gap-xl lg:grid-cols-[minmax(0,1fr)_minmax(0,20rem)]">
        <div className="flex min-w-0 max-w-sm flex-col gap-lg">
          <CreatePrompt commands={props.commands} />
          <AddForm {...props} />
        </div>

        <aside className="flex min-w-0 flex-col gap-xs">
          <h2 className="type-heading-xs text-strong">Your member address</h2>
          <p className="type-body-sm text-subtle">
            To join someone's multisig, give them this address. Once they add it, add the multisig
            here.
          </p>
          <Address value={props.wallet.vault} variant="field" />
        </aside>
      </div>
    </Page>
  );
}

/// Starts the create command in the wallet's box, where the person fills in the members.
function CreatePrompt({ commands }: { commands: RowCommands }) {
  const create = actionsIn(commands.context.offered, "wallet").find(
    (action) => action.id === MULTISIG_CREATE
  );
  if (create === undefined) return null;

  return (
    <div className="flex flex-col items-start gap-xs">
      <Button variant="secondary" onClick={() => commands.onStart(commandAt(create))}>
        Create a multisig
      </Button>
      <p className="type-body-sm text-subtle">Once it lands, this page asks for its name.</p>
    </div>
  );
}

type Lookup =
  | { kind: "found"; multisig: MultisigReading }
  | { kind: "notMember" }
  | { kind: "notMultisig" }
  | { kind: "notAddress" };

/// The multisig at `address`, read from devnet. The page adds it only when the vault is a member.
async function lookUp(address: string, wallet: WalletState): Promise<Lookup> {
  if (!isAddress(address)) return { kind: "notAddress" };

  const read = await findMultisig(address, wallet.offered);
  if (read === null) return { kind: "notMultisig" };
  if (!read.members.includes(wallet.vault)) return { kind: "notMember" };

  return { kind: "found", multisig: read };
}

function AddForm(props: Props) {
  const [address, setAddress] = useState(props.address ?? "");
  const finding = useMutation({ mutationFn: (value: string) => lookUp(value, props.wallet) });
  const lookup = finding.data ?? null;
  const { mutate: find, isIdle } = finding;
  const given = props.address;
  const offered = props.wallet.offered !== null;

  useEffect(() => {
    if (given !== undefined && offered && isIdle) find(given);
  }, [given, offered, isIdle, find]);

  return (
    <div className="flex flex-col gap-lg">
      <Field.Root>
        <Field.Label>Multisig address</Field.Label>
        <div className="flex gap-2xs">
          <Input
            id="multisig-address"
            className="min-w-0 flex-1"
            value={address}
            placeholder="Paste the multisig's address"
            onChange={(e) => {
              setAddress(e.target.value);
              finding.reset();
            }}
          />
          <Button
            variant="secondary"
            disabled={address.trim() === "" || finding.isPending}
            onClick={() => finding.mutate(address.trim())}
          >
            {finding.isPending ? "Finding…" : "Find"}
          </Button>
        </div>
      </Field.Root>

      {finding.isError && (
        <p className="type-body-xs text-danger">{describeUnknown(finding.error)}</p>
      )}
      {lookup?.kind === "notMultisig" && (
        <p className="type-body-xs text-danger">
          That address holds no multisig that the registry reads.
        </p>
      )}
      {lookup?.kind === "notAddress" && (
        <p className="type-body-xs text-danger">That is not a Solana address.</p>
      )}
      {lookup?.kind === "notMember" && (
        <Alert.Root tone="warning">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <Alert.Title>
              {nameText(shownName(props.wallet.vault, props.wallet))} is not a member
            </Alert.Title>
            <Alert.Description>
              Ask a member to propose adding your address, {short(props.wallet.vault)}. Then add the
              multisig here.
            </Alert.Description>
          </div>
        </Alert.Root>
      )}
      {lookup?.kind === "found" && <FoundMultisig {...props} multisig={lookup.multisig} />}
    </div>
  );
}

/// Adding a multisig labels it in the owner's book, which the owner signs. The registry refuses a
/// label that the book holds for another address.
function FoundMultisig(props: Props & { multisig: MultisigReading }) {
  const { multisig } = props;
  const session = useSession();
  const lane = useLane();
  const [name, setName] = useState("");
  const adding = useMutation({
    mutationFn: async (taken: number) => {
      const row = followedRow({ address: multisig.address, name: name.trim() });
      const landed = await labelRow(session, props.commands.context, taken, row);
      await props.onAdd(multisig, landed);
    },
  });
  const added = props.wallet.multisigs.some((m) => m.address === multisig.address);
  const others = multisig.members
    .filter((member) => member !== props.wallet.vault)
    .map((member) => nameText(shownName(member, props.wallet)));

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>{nameText(shownName(props.wallet.vault, props.wallet))} is a member</Card.Title>
      <Card.Description className="wrap-anywhere">
        {multisig.threshold} of {multisig.members.length} approve each proposal. The other members:{" "}
        {others.join(", ")}.
      </Card.Description>
      <Field.Root>
        <Field.Label>Name it</Field.Label>
        <Input
          id="found-name"
          value={name}
          placeholder="Ops"
          onChange={(e) => {
            setName(e.target.value);
            adding.reset();
          }}
        />
        <Field.Description>
          The name is a label in your book, so the texts you sign print it. Anyone can read it
          onchain.
        </Field.Description>
      </Field.Root>
      {adding.isError && <TransactionFailure error={adding.error} />}
      <Button
        className="self-start"
        disabled={added || name.trim() === "" || lane === null || adding.isPending}
        onClick={() => lane !== null && adding.mutate(lane)}
      >
        {added ? "Already added" : adding.isPending ? "Signing the label…" : "Add multisig"}
      </Button>
    </Card.Root>
  );
}
