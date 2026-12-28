import type { ChainedInput, Recipe, SignStep } from "@intents/client/service";
import { JsonView } from "@/components/JsonView";
import { TokenAmount } from "@/components/TokenAmount";
import { explorerUrl, shortAddress } from "@/known";
import { nameOf } from "@/names";
import { useListEntries } from "@/queries";
import type { Verified } from "@/verifier";

export function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="data-row">
      <span className="dr-label">{label}</span>
      <span className="dr-value">{value}</span>
    </div>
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
    <div className="data-row">
      <span className="dr-label">{label}</span>
      <span className="dr-value">
        <a href={explorerUrl("address", address)} target="_blank" rel="noreferrer">
          {shortAddress(address)}
        </a>
        {sub !== undefined && <span className="section-sub"> {sub}</span>}
      </span>
    </div>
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
    <div className="data-rows">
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
    </div>
  );
}

/// The estimate of each value that an intent reads from an earlier intent. It stands apart from the
/// text, because the signer approves the source and not a number.
export function Estimates({ chained }: { chained: readonly (readonly ChainedInput[])[] }) {
  return chained.flatMap((inputs, position) =>
    inputs.map((input) => (
      // biome-ignore lint/suspicious/noArrayIndexKey: an intent's position in the plan is its identity.
      <div key={`${position}/${input.input}`} className="callout callout-amber">
        <Estimate input={input} reader={position + 1} />
      </div>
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
    <details key={data} className="inside">
      <summary>
        Proposed as {intent.interface} through {intent.implementation}
      </summary>
      <JsonView value={intent} />
    </details>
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
    <div className="table-wrap">
      <table>
        <thead>
          <tr>
            <th>#</th>
            <th>Program</th>
            <th>Part</th>
            <th>Compute units</th>
            <th>Accounts</th>
            <th>Data</th>
          </tr>
        </thead>
        <tbody>
          {(step.instructions ?? []).map((instruction, position) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: an instruction's position is its identity.
            <tr key={position}>
              <td>{position}</td>
              <td>
                {nameOf(instruction.programAddress, [], entries) ??
                  shortAddress(instruction.programAddress)}
              </td>
              <td>{part(position)}</td>
              <td>{step.simulation.unitsByInstruction[position] ?? "builtin"}</td>
              <td>{instruction.accounts.length}</td>
              <td>{atob(instruction.data).length} B</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function VerifiedResult({ verified }: { verified: Verified }) {
  const proves = verified.matches && verified.unverified.length === 0;
  const unverified = verified.unverified.join(", ") || "none";

  if (verified.intents.length === 0) {
    return (
      <div className="callout callout-red">
        No execute proves this transaction. Instructions in no segment: {unverified}.
      </div>
    );
  }

  return (
    <div className={`callout ${proves ? "callout-green" : "callout-amber"}`}>
      {proves
        ? "The transaction proves the step's message, and every instruction is in a segment."
        : `The message ${verified.matches ? "matches" : "differs"}. Instructions in no segment: ${unverified}.`}
    </div>
  );
}
