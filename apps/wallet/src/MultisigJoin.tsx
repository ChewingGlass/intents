import { RiCloseLine } from "@remixicon/react";
import type { TextStep } from "@sdp/intents-client/service";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Autocomplete } from "@solana/ui/autocomplete";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { Select } from "@solana/ui/select";
import { Tabs } from "@solana/ui/tabs";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { describeUnknown, fail } from "@/devnet/errors";
import { run } from "@/devnet/intent";
import { useLane } from "@/devnet/lanes";
import { type MultisigDraft, type PlannedCreate, planCreate } from "@/devnet/multisig-create";
import { readMultisig, readNewMultisig } from "@/devnet/multisig-reading";
import { signOwnerText } from "@/devnet/owner";
import { useSession } from "@/devnet/session-context";
import { isAddress, short } from "./addresses";

import { type MultisigAccount, memberName, type WalletState } from "./data";
import { Page } from "./Shell";
import { SignedText } from "./SignedText";

interface Props {
  wallet: WalletState;
  developer: boolean;
  onAdd: (multisig: MultisigAccount, created: boolean) => void;
}

/// Joining a multisig needs nothing from the wallet: a member adds the vault's address to theirs.
/// Creating one is an intent that the vault pays the rent of, so the owner signs its text.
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

/// The text of the new multisig, planned from the form, then the owner's signature and the read of
/// the multisig from devnet.
function useCreate(props: Props, name: string) {
  const session = useSession();
  const lane = useLane();
  const review = useMutation({
    mutationFn: (draft: MultisigDraft) =>
      planCreate(
        draft,
        props.wallet,
        session.payer,
        lane ?? fail({ kind: "wallet", reason: "No lane is free yet." })
      ),
  });
  const sign = useMutation({
    mutationFn: async (created: PlannedCreate) => {
      const signText = (step: TextStep) => signOwnerText(session.owner, step.text);
      await run(created.planned, signText, session.payer, [created.createKey]);

      const { vault, feePayer } = props.wallet;
      return { ...(await readNewMultisig(created.multisig, vault, feePayer)), name: name.trim() };
    },
    onSuccess: (multisig) => props.onAdd(multisig, true),
  });

  return { review, sign };
}

function CreateForm(props: Props) {
  const [name, setName] = useState("");
  const [others, setOthers] = useState<string[]>([""]);
  const [threshold, setThreshold] = useState(2);
  const creating = useCreate(props, name);
  const replanned =
    <T,>(set: (value: T) => void) =>
    (value: T) => {
      creating.review.reset();
      set(value);
    };

  const addresses = others.map((text) => resolveMember(text, props.wallet));
  const chosen = addresses.filter((address) => address !== null);
  const size = others.length + 1;
  const taken = props.wallet.multisigs.some((m) => m.name === name.trim());
  const unique =
    new Set(addresses).size === addresses.length && !addresses.includes(props.wallet.vault);
  const ready =
    name.trim() !== "" &&
    !taken &&
    chosen.length === addresses.length &&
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
        onOthers={replanned(setOthers)}
      />

      <Field.Root>
        <Field.Label>Approvals needed</Field.Label>
        <ThresholdSelect
          size={size}
          value={Math.min(threshold, size)}
          onChange={replanned(setThreshold)}
        />
        <Field.Description>
          Each proposal runs once {Math.min(threshold, size)} of {size} members approve it.
        </Field.Description>
      </Field.Root>

      <CreateReview
        creating={creating}
        developer={props.developer}
        ownerWallet={props.wallet.ownerWallet}
        ready={ready}
        draft={{ members: [props.wallet.vault, ...chosen], threshold: Math.min(threshold, size) }}
      />
    </div>
  );
}

/// "Review" plans the text. Changing the form drops the plan, so the text always matches the form.
function CreateReview(props: {
  creating: ReturnType<typeof useCreate>;
  developer: boolean;
  ownerWallet: string;
  ready: boolean;
  draft: MultisigDraft;
}) {
  const { review, sign } = props.creating;
  const planned = review.data;
  const failure = review.error ?? sign.error;

  return (
    <>
      {planned === undefined ? (
        <Button
          className="self-start"
          disabled={!props.ready || review.isPending}
          onClick={() => review.mutate(props.draft)}
        >
          {review.isPending ? "Asking the registry for the text…" : "Review"}
        </Button>
      ) : (
        <>
          <SignedText
            planned={planned.planned}
            guarantees={planned.guarantees}
            signed={sign.isPending || sign.isSuccess}
            developer={props.developer}
          />
          <Button
            className="self-start"
            disabled={sign.isPending}
            onClick={() => sign.mutate(planned)}
          >
            {sign.isPending ? "Creating…" : `Sign in ${props.ownerWallet}`}
          </Button>
        </>
      )}
      {failure !== null && <p className="type-body-xs text-danger">{describeUnknown(failure)}</p>}
    </>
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
  | { kind: "notMultisig" }
  | { kind: "notAddress" };

/// The multisig at `address`, read from devnet. The page adds it only when the vault is a member.
async function lookUp(address: string, wallet: WalletState): Promise<Lookup> {
  if (!isAddress(address)) return { kind: "notAddress" };

  const read = await readMultisig(address, wallet.vault, wallet.feePayer);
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
        <p className="type-body-xs text-danger">That address holds no Squads multisig.</p>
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
