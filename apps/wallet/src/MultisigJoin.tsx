import { isAddress, short } from "@sdp/intents-command/model/addresses";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { describeUnknown } from "@/devnet/errors";
import { findMultisig } from "@/devnet/multisig-reading";

import { type MultisigAccount, memberName, type WalletState } from "./data";
import { Page } from "./Shell";

interface Props {
  wallet: WalletState;
  developer: boolean;
  onAdd: (multisig: MultisigAccount, created: boolean) => void;
}

/// Joining a multisig needs nothing from the wallet: a member adds the vault's address to theirs.
export function JoinMultisig(props: Props) {
  return (
    <Page
      title="Add a multisig"
      description="Share a vault with others. Nothing leaves it until enough members approve."
    >
      <div className="grid grid-cols-1 gap-xl lg:grid-cols-[minmax(0,1fr)_minmax(0,20rem)]">
        <div className="flex min-w-0 max-w-sm flex-col gap-lg">
          <p className="type-body-sm text-subtle">
            To create one, type create multisig in the wallet's box. Its address shows in the
            activity once it lands. Add it here by that address.
          </p>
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

type Lookup =
  | { kind: "found"; multisig: MultisigAccount }
  | { kind: "notMember" }
  | { kind: "notMultisig" }
  | { kind: "notAddress" };

/// The multisig at `address`, read from devnet. The page adds it only when the vault is a member.
async function lookUp(address: string, wallet: WalletState): Promise<Lookup> {
  if (!isAddress(address)) return { kind: "notAddress" };

  const read = await findMultisig(address, wallet.offered);
  if (read === null) return { kind: "notMultisig" };
  if (!read.members.includes(wallet.vault)) return { kind: "notMember" };

  return { kind: "found", multisig: { ...read, name: "" } };
}

function AddForm(props: Props) {
  const [address, setAddress] = useState("");
  const [name, setName] = useState("");
  const finding = useMutation({ mutationFn: (value: string) => lookUp(value, props.wallet) });
  const lookup = finding.data ?? null;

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
            <Alert.Title>Your vault is not a member</Alert.Title>
            <Alert.Description>
              Ask a member to propose adding your address, {short(props.wallet.vault)}. Then add the
              multisig here.
            </Alert.Description>
          </div>
        </Alert.Root>
      )}
      {lookup?.kind === "found" && (
        <FoundMultisig {...props} multisig={lookup.multisig} name={name} onName={setName} />
      )}
    </div>
  );
}

function FoundMultisig(
  props: Props & { multisig: MultisigAccount; name: string; onName: (name: string) => void }
) {
  const { multisig } = props;
  const added = props.wallet.multisigs.some((m) => m.address === multisig.address);
  const taken = props.wallet.multisigs.some((m) => m.name === props.name.trim());
  const others = multisig.members
    .filter((member) => member !== props.wallet.vault)
    .map((member) => memberName(member, props.wallet));

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Your vault is a member</Card.Title>
      <Card.Description className="wrap-anywhere">
        {multisig.threshold} of {multisig.members.length} approve each proposal. The other members:{" "}
        {others.join(", ")}.
      </Card.Description>
      <Field.Root>
        <Field.Label>Name it</Field.Label>
        <Input
          id="found-name"
          value={props.name}
          placeholder="Ops"
          onChange={(e) => props.onName(e.target.value)}
        />
        {taken && !added && (
          <Field.Description className="text-danger">
            You already have a multisig with that name
          </Field.Description>
        )}
      </Field.Root>
      <Button
        className="self-start"
        disabled={added || taken || props.name.trim() === ""}
        onClick={() => props.onAdd({ ...multisig, name: props.name.trim() }, false)}
      >
        {added ? "Already added" : "Add multisig"}
      </Button>
    </Card.Root>
  );
}
