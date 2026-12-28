// What a send shows before the wallet signs: the text that the signer reads, the browser's check of
// the transaction against it, and the step's instructions.

import type { SignStep } from "@intents/client/service";
import type { Wallet } from "@/api";
import { CODE_BOX } from "@/components/Code";
import { Details } from "@/components/Details";
import { Notice } from "@/components/Notice";
import { Pending } from "@/components/Pending";
import { Estimates, Instructions, ProposedAs, StepRows } from "@/components/Plan";
import { shortAddress } from "@/known";
import { sections, tokens } from "@/message";
import { useListEntries } from "@/queries";
import type { SigningReview } from "@/signing";

/// The browser's verification of one step, by the step's message bytes.
export type Check =
  | { state: "checking" }
  | { state: "done"; review: SigningReview }
  | { state: "failed"; message: string };

export function SignView(props: { step: SignStep; check: Check | undefined; wallets: Wallet[] }) {
  const { step } = props;

  return (
    <>
      <Approval message={step.message} wallets={props.wallets} />
      <Estimates chained={step.intents.map((planned) => planned.chained ?? [])} />
      <CheckLine check={props.check} />
      <ProposedAs step={step} />
      <Details
        summary={`What is inside: ${step.instructions?.length ?? "no"} instructions, ${Number(step.simulation.unitsConsumed).toLocaleString()} compute units`}
      >
        <StepRows step={step} recipe={null} />
        {step.instructions !== undefined && <Instructions step={step} />}
      </Details>
    </>
  );
}

/// The approval starts with the implementation. The rest of the text, and the exact text with its
/// signed line breaks, open below it.
function Approval({ message, wallets }: { message: string; wallets: Wallet[] }) {
  const [what = [], ...rest] = sections(message);

  return (
    <div className="flex min-w-0 flex-col gap-xs rounded-item bg-emphasized p-md">
      <p className="type-body-xs-strong text-subtle">The signer reads</p>
      <p className="flex flex-col type-body-sm-strong text-strong wrap-anywhere">
        <Parts parts={what} wallets={wallets} />
      </p>
      {rest.length > 0 && (
        <Details summary="The rest of the text">
          {rest.map((section) => (
            <p
              key={section.join("|")}
              className="flex flex-col type-body-sm text-subtle wrap-anywhere"
            >
              <Parts parts={section} wallets={wallets} />
            </p>
          ))}
        </Details>
      )}
      <Details summary="Exact text">
        <pre className={`${CODE_BOX} whitespace-pre-wrap wrap-anywhere`}>{message}</pre>
      </Details>
    </div>
  );
}

/// The text of each part as it is. An address that the text holds in full shows short, with the
/// name that the playground knows for it.
function Parts(props: { parts: string[]; wallets: Wallet[] }) {
  const entries = useListEntries();

  return props.parts.map((part, index) => (
    // biome-ignore lint/suspicious/noArrayIndexKey: a part's position in its section is its identity.
    <span key={index}>
      {tokens(part, props.wallets, entries).map((token, at) =>
        "text" in token ? (
          token.text
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: a token's position is its identity.
          <span key={at} title={token.address} className="rounded-xs bg-sunken px-2xs type-mono-xs">
            {shortAddress(token.address)}
            {token.name !== null && <span className="text-subtle"> {token.name}</span>}
          </span>
        )
      )}
    </span>
  ));
}

function CheckLine({ check }: { check: Check | undefined }) {
  if (check === undefined || check.state === "checking") {
    return <Pending>Checking in your browser…</Pending>;
  }

  if (check.state === "failed") {
    return <Notice tone="danger">{check.message}</Notice>;
  }

  const { verified } = check.review;

  if (verified.intents.length === 0) {
    return <Notice tone="danger">Nothing onchain checks this transaction.</Notice>;
  }

  if (!verified.matches) {
    return <Notice tone="danger">The transaction does not do what this says.</Notice>;
  }

  return verified.unverified.length > 0 ? (
    <Notice tone="warning">
      Instructions {verified.unverified.join(", ")} are outside every checked segment.
    </Notice>
  ) : (
    <Notice tone="success">
      Your browser read the transaction against the registry: it does exactly this.
    </Notice>
  );
}
