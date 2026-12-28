import type { ChainedInput, Recipe, SignStep } from "@intents/client/service";
import { RiExternalLinkLine } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Link } from "@solana/ui/link";
import { List } from "@solana/ui/list";
import { Table } from "@solana/ui/table";
import type { ReactNode } from "react";
import { Details } from "@/components/Details";
import { JsonView } from "@/components/JsonView";
import { Notice } from "@/components/Notice";
import { TokenAmount } from "@/components/TokenAmount";
import { explorerUrl, shortAddress } from "@/known";
import { nameOf } from "@/names";
import { useListEntries } from "@/queries";
import type { Verified } from "@/verifier";

/// Rows of a name and its value.
export function Rows(props: { label: string; children: ReactNode }) {
  return <List.Root aria-label={props.label}>{props.children}</List.Root>;
}

export function Row({ label, value }: { label: string; value: ReactNode }) {
  return (
    <List.Item>
      <List.Content>
        <List.Label>{label}</List.Label>
      </List.Content>
      <List.End>
        <List.Value className="wrap-anywhere">{value}</List.Value>
      </List.End>
    </List.Item>
  );
}

export function AddressRow({
  label,
  address,
  sub,
}: {
  label: string;
  address: string;
  sub?: string | undefined;
}) {
  return (
    <List.Item>
      <List.Content>
        <List.Label>{label}</List.Label>
        {sub !== undefined && <List.Description>{sub}</List.Description>}
      </List.Content>
      <List.End>
        <List.Value className="flex items-center gap-2xs">
          <Address value={address} />
          <ExplorerLink kind="address" value={address} />
        </List.Value>
      </List.End>
    </List.Item>
  );
}

/// An icon link to the explorer's page of an address or a transaction.
export function ExplorerLink(props: { kind: "address" | "tx"; value: string }) {
  return (
    <Link
      href={explorerUrl(props.kind, props.value)}
      target="_blank"
      rel="noreferrer"
      aria-label="Open in the explorer"
      className="inline-flex"
    >
      <RiExternalLinkLine aria-hidden className="size-icon-xs" />
    </Link>
  );
}

export function StepRows({ step, recipe }: { step: SignStep; recipe: Recipe | null }) {
  const transaction = step.transaction;
  const checks = step.message.match(/(not checked onchain|checked onchain: [a-z ]+)/g);
  const instructions =
    step.instructions === undefined
      ? recipe === "shielded"
        ? "proved by the spender"
        : "signed by the provider"
      : String(step.instructions.length);

  return (
    <Rows label="Step">
      <Row label="Message" value={`${new TextEncoder().encode(step.message).length} bytes`} />
      <Row label="Instructions" value={instructions} />
      <Row label="Compute units" value={step.simulation.unitsConsumed} />
      <Row
        label="Signers"
        value={step.signers.map((signer) => shortAddress(signer.address)).join(", ")}
      />
      <Row label="Onchain" value={checks?.join("; ") ?? "not checked onchain"} />
      {transaction !== undefined && (
        <Row label="Transaction version" value={String(transaction.version)} />
      )}
      {transaction?.lastValidBlockHeight != null && (
        <Row label="Expires at block height" value={transaction.lastValidBlockHeight} />
      )}
    </Rows>
  );
}

/// The estimate of each value that an intent reads from an earlier intent. It stands apart from the
/// text, because the signer approves the source and not a number.
export function Estimates({ chained }: { chained: readonly (readonly ChainedInput[])[] }) {
  return chained.flatMap((inputs, position) =>
    inputs.map((input) => (
      // biome-ignore lint/suspicious/noArrayIndexKey: an intent's position in the plan is its identity.
      <Notice key={`${position}/${input.input}`} tone="warning">
        <Estimate input={input} reader={position + 1} />
      </Notice>
    ))
  );
}

function Estimate({ input, reader }: { input: ChainedInput; reader: number }) {
  const { from, estimate } = input;
  const amount =
    estimate.mint === null ? (
      estimate.amount
    ) : (
      <TokenAmount mint={estimate.mint} amount={estimate.amount} />
    );

  switch (input.measurement) {
    case "increase":
      return (
        <>
          Estimate, not in the signed text: intent {reader} spends about {amount}. It spends all
          that intent {from.intent + 1} adds when the transaction lands, which can be more or less.
        </>
      );
    case "field":
      return (
        <>
          Estimate, not in the signed text: intent {reader} uses about {amount}. It uses{" "}
          {from.output} of intent {from.intent + 1} when the transaction lands, which can differ.
        </>
      );
    default:
      return input.measurement satisfies never;
  }
}

/// The intent of each stored transaction that the step votes on, which the service read from its
/// stored `execute`. The signer's message shows what it does.
export function ProposedAs({ step }: { step: SignStep }) {
  const found = step.intents.flatMap((planned) => planned.foundStoredExecutes ?? []);

  return found.map(({ data, intent }) => (
    <Details
      key={data}
      summary={`Proposed as ${intent.interface} through ${intent.implementation}`}
    >
      <JsonView value={intent} />
    </Details>
  ));
}

/// Each instruction with its part of the plan: the `execute` that holds every step, or a built
/// instruction that runs at the top level.
export function Instructions({ step }: { step: SignStep }) {
  const entries = useListEntries();
  const part = (position: number) => {
    if (step.intents.some((planned) => planned.verify === position)) return "execute";
    if (
      step.intents.some((planned) => position >= planned.span.start && position < planned.span.end)
    )
      return "built";

    return "";
  };

  return (
    <div className="min-w-0 overflow-x-auto">
      <Table.Root>
        <Table.Header>
          <Table.Row>
            <Table.Head data-numeric>#</Table.Head>
            <Table.Head>Program</Table.Head>
            <Table.Head>Part</Table.Head>
            <Table.Head data-numeric>Compute units</Table.Head>
            <Table.Head data-numeric>Accounts</Table.Head>
            <Table.Head data-numeric>Data</Table.Head>
          </Table.Row>
        </Table.Header>
        <Table.Body>
          {(step.instructions ?? []).map((instruction, position) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: an instruction's position is its identity.
            <Table.Row key={position}>
              <Table.Cell data-numeric>{position}</Table.Cell>
              <Table.Cell>
                {nameOf(instruction.programAddress, [], entries) ??
                  shortAddress(instruction.programAddress)}
              </Table.Cell>
              <Table.Cell>{part(position)}</Table.Cell>
              <Table.Cell data-numeric>
                {step.simulation.unitsByInstruction[position] ?? "builtin"}
              </Table.Cell>
              <Table.Cell data-numeric>{instruction.accounts.length}</Table.Cell>
              <Table.Cell data-numeric>{atob(instruction.data).length} B</Table.Cell>
            </Table.Row>
          ))}
        </Table.Body>
      </Table.Root>
    </div>
  );
}

export function VerifiedResult({ verified }: { verified: Verified }) {
  const proves = verified.matches && verified.unverified.length === 0;
  const unverified = verified.unverified.join(", ") || "none";

  if (verified.intents.length === 0) {
    return (
      <Notice tone="danger">
        No execute proves this transaction. Instructions in no segment: {unverified}.
      </Notice>
    );
  }

  return (
    <Notice tone={proves ? "success" : "warning"}>
      {proves
        ? "The transaction proves the step's message, and every instruction is in a segment."
        : `The message ${verified.matches ? "matches" : "differs"}. Instructions in no segment: ${unverified}.`}
    </Notice>
  );
}
