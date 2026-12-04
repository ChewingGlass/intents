import { RiCloseLine } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Autocomplete } from "@solana/ui/autocomplete";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { Select } from "@solana/ui/select";
import { Tabs } from "@solana/ui/tabs";
import { useState } from "react";
import { isAddress, short } from "./addresses";

import { type MultisigAccount, memberName, type WalletState } from "./data";
import { Page } from "./Shell";

interface Props {
  wallet: WalletState;
  onAdd: (multisig: MultisigAccount, created: boolean) => void;
}

/// Joining a multisig needs nothing from the wallet: a member adds the vault's address to theirs.
/// Creating one is a Squads transaction that the page pays for, and the vault signs nothing.
export function JoinMultisig(props: Props) {
  return (
    <Page
      title="Add a multisig"
      description="Share a vault with others. Nothing leaves it until enough members approve."
    >
      <div className="grid grid-cols-1 gap-xl lg:grid-cols-[minmax(0,1fr)_minmax(0,20rem)]">
        <Tabs.Root
          defaultValue={props.wallet.multisigs.length === 0 ? "create" : "add"}
          className="min-w-0 max-w-sm"
        >
          <Tabs.List>
            <Tabs.Tab value="create">Create</Tabs.Tab>
            <Tabs.Tab value="add">Add existing</Tabs.Tab>
            <Tabs.Indicator />
          </Tabs.List>
          <Tabs.Panel value="create" className="pt-lg">
            <CreateForm {...props} />
          </Tabs.Panel>
          <Tabs.Panel value="add" className="pt-lg">
            <AddForm {...props} />
          </Tabs.Panel>
        </Tabs.Root>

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

/// A member as typed: a contact's name or an address. Returns the address, or null.
function resolveMember(text: string, wallet: WalletState): string | null {
  const known = wallet.book.find((entry) => entry.name === text)?.address;
  return known ?? (isAddress(text) ? text : null);
}

function CreateForm(props: Props) {
  const [name, setName] = useState("");
  const [others, setOthers] = useState<string[]>([""]);
  const [threshold, setThreshold] = useState(2);

  const addresses = others.map((text) => resolveMember(text, props.wallet));
  const size = others.length + 1;
  const taken = props.wallet.multisigs.some((m) => m.name === name.trim());
  const unique =
    new Set(addresses).size === addresses.length && !addresses.includes(props.wallet.vault);
  const ready =
    name.trim() !== "" &&
    !taken &&
    addresses.every((a) => a !== null) &&
    unique &&
    threshold <= size;

  return (
    <div className="flex flex-col gap-lg">
      <Field.Root>
        <Field.Label>Name</Field.Label>
        <Input
          id="multisig-name"
          value={name}
          placeholder="Ops"
          onChange={(e) => setName(e.target.value)}
        />
        {taken && (
          <Field.Description className="text-danger">
            You already have a multisig with that name
          </Field.Description>
        )}
      </Field.Root>

      <MemberList
        wallet={props.wallet}
        others={others}
        addresses={addresses}
        onOthers={setOthers}
      />

      <Field.Root>
        <Field.Label>Approvals needed</Field.Label>
        <ThresholdSelect size={size} value={Math.min(threshold, size)} onChange={setThreshold} />
        <Field.Description>
          Each proposal runs once {Math.min(threshold, size)} of {size} members approve it.
        </Field.Description>
      </Field.Root>

      <p className="type-body-xs text-subtle">
        This page pays for the account. Your wallet signs nothing, because nothing leaves your
        vault.
      </p>

      <Button className="self-start" disabled>
        Create multisig
      </Button>
      {ready && (
        <p className="type-body-xs text-subtle">Creating a Squads multisig on devnet comes next.</p>
      )}
    </div>
  );
}

function MemberList(props: {
  wallet: WalletState;
  others: string[];
  addresses: (string | null)[];
  onOthers: (others: string[]) => void;
}) {
  const { others } = props;

  return (
    <div className="flex flex-col gap-xs">
      <span className="type-label-md text-strong">Members</span>
      <span className="type-body-sm text-subtle">You, {short(props.wallet.vault)}</span>
      {others.map((text, index) => (
        <MemberRow
          // biome-ignore lint/suspicious/noArrayIndexKey: each row's value lives in this list, not in the row.
          key={index}
          value={text}
          wallet={props.wallet}
          invalid={text !== "" && props.addresses[index] === null}
          onChange={(value) =>
            props.onOthers(others.map((other, i) => (i === index ? value : other)))
          }
          onRemove={() => props.onOthers(others.filter((_, i) => i !== index))}
        />
      ))}
      <Button
        variant="ghost"
        size="sm"
        trim="start"
        className="self-start"
        onClick={() => props.onOthers([...others, ""])}
      >
        Add a member
      </Button>
    </div>
  );
}

function MemberRow(props: {
  value: string;
  wallet: WalletState;
  invalid: boolean;
  onChange: (value: string) => void;
  onRemove: () => void;
}) {
  return (
    <div className="flex items-center gap-2xs">
      <Autocomplete.Root
        items={props.wallet.book.map((entry) => entry.name)}
        value={props.value}
        onValueChange={props.onChange}
        openOnInputClick
      >
        <Autocomplete.InputGroup
          className="min-w-0 flex-1"
          data-invalid={props.invalid ? "" : undefined}
        >
          <Autocomplete.Input aria-label="Member" placeholder="Contact or address" />
        </Autocomplete.InputGroup>
        <Autocomplete.Portal>
          <Autocomplete.Positioner>
            <Autocomplete.Popup>
              <Autocomplete.Empty>No contact has that name. Paste an address.</Autocomplete.Empty>
              <Autocomplete.List>
                {(contact: string) => (
                  <Autocomplete.Item key={contact} value={contact}>
                    {contact}
                  </Autocomplete.Item>
                )}
              </Autocomplete.List>
            </Autocomplete.Popup>
          </Autocomplete.Positioner>
        </Autocomplete.Portal>
      </Autocomplete.Root>
      <Button variant="ghost" size="sm" aria-label="Remove member" onClick={props.onRemove}>
        <RiCloseLine aria-hidden />
      </Button>
    </div>
  );
}

function ThresholdSelect(props: {
  size: number;
  value: number;
  onChange: (value: number) => void;
}) {
  const items = Array.from({ length: props.size }, (_, i) => ({
    value: String(i + 1),
    label: `${i + 1} of ${props.size}`,
  }));

  return (
    <Select.Root
      items={items}
      value={String(props.value)}
      onValueChange={(value) => value && props.onChange(Number(value))}
    >
      <Select.Trigger aria-label="Approvals needed">
        <Select.Value />
        <Select.Icon />
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner>
          <Select.Popup>
            <Select.List>
              {items.map((item) => (
                <Select.Item key={item.value} value={item.value}>
                  <Select.ItemIndicator />
                  <Select.ItemText>{item.label}</Select.ItemText>
                </Select.Item>
              ))}
            </Select.List>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

type Lookup =
  | { kind: "found"; multisig: MultisigAccount }
  | { kind: "notMember" }
  | { kind: "notAddress" };

/// The page does not read Squads accounts yet, so it finds no multisig with this vault as a member.
function lookUp(address: string): Lookup {
  return isAddress(address) ? { kind: "notMember" } : { kind: "notAddress" };
}

function AddForm(props: Props) {
  const [address, setAddress] = useState("");
  const [lookup, setLookup] = useState<Lookup | null>(null);
  const [name, setName] = useState("");

  const find = (value: string) => {
    const result = lookUp(value.trim());
    setLookup(result);
    if (result.kind === "found") setName(result.multisig.name);
  };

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
              setLookup(null);
            }}
          />
          <Button
            variant="secondary"
            disabled={address.trim() === ""}
            onClick={() => find(address)}
          >
            Find
          </Button>
        </div>
      </Field.Root>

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
  const others = multisig.members
    .filter((member) => member !== props.wallet.vault)
    .map((member) => memberName(member, props.wallet));

  return (
    <Card.Root variant="elevated" size="sm">
      <Card.Title>Your vault is a member</Card.Title>
      <Card.Description>
        {multisig.threshold} of {multisig.members.length} approve each proposal. The other members:{" "}
        {others.join(", ")}.
      </Card.Description>
      <Field.Root>
        <Field.Label>Name it</Field.Label>
        <Input id="found-name" value={props.name} onChange={(e) => props.onName(e.target.value)} />
      </Field.Root>
      <Button
        className="self-start"
        disabled={added || props.name.trim() === ""}
        onClick={() => props.onAdd({ ...multisig, name: props.name.trim() }, false)}
      >
        {added ? "Already added" : "Add multisig"}
      </Button>
    </Card.Root>
  );
}
