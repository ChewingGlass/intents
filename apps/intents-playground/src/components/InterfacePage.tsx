import {
  type Candidate,
  type CandidateStatus,
  checkText,
  deprecationText,
  type InterfaceDocument,
  type ListedImplementation,
  type ListedInterface,
  ServiceError,
} from "@intents/client/service";
import { RiCheckLine } from "@remixicon/react";
import { Badge, type BadgeTone } from "@solana/ui/badge";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Radio } from "@solana/ui/radio";
import { RadioGroup } from "@solana/ui/radio-group";
import type { Wallet } from "@/api";
import type { Chaining, EarlierIntent } from "@/chained";
import { EarlierIntents } from "@/components/EarlierIntents";
import { FeePayerField } from "@/components/Field";
import { InputField } from "@/components/InputField";
import { LoadFailure } from "@/components/LoadFailure";
import { Notice } from "@/components/Notice";
import { Panel } from "@/components/Panel";
import { Pending, Quiet } from "@/components/Pending";
import { PrivacyRing } from "@/components/PrivacyRing";
import { WalletMenu } from "@/components/WalletMenu";
import type { FormValues } from "@/intent";
import type { Suggestion } from "@/labels";
import { useImplementationVersion } from "@/queries";
import { type RenderedIntent, useRendered } from "@/rendered";

interface Props {
  listed: ListedInterface;
  /// The plan request that the form writes. The service's words for it replace the templates.
  request: object;
  document: InterfaceDocument;
  values: FormValues;
  wallets: Wallet[];
  suggestions: Suggestion[] | null;
  feePayer: string;
  candidates: Candidate[] | null;
  /// The selected implementation's index, whose definition adds guarantees.
  implementation: ListedImplementation | null;
  /// The matches read that failed, with the call that reads it again.
  candidatesFailure: { error: Error; retry: () => unknown } | null;
  selected: Candidate | null;
  earlier: readonly EarlierIntent[];
  chaining: Chaining;
  onAddIntent: (() => void) | null;
  onRemoveLastIntent: () => void;
  onValue: (name: string, value: string) => void;
  onFeePayer: (address: string) => void;
  onSelect: (candidate: Candidate) => void;
}

/// The interface as an endpoint: its display is the title, its inputs are the form, and its
/// postconditions read as guarantees. Each implementation shows whether its `applies` checks hold.
/// The templates show as the interface writes them until the service plans the request and renders
/// them.
export function InterfacePage(props: Props) {
  const { listed, document } = props;
  const plan = useRendered(JSON.stringify(props.request));
  const rendered = plan?.intents.at(-1) ?? null;

  return (
    <section className="flex min-w-0 flex-col gap-lg">
      <header className="flex flex-wrap items-start justify-between gap-md">
        <div className="flex min-w-0 flex-col gap-2xs">
          <p className="flex flex-wrap items-center gap-xs type-body-sm text-subtle wrap-anywhere">
            {listed.id} · {listed.shown}
            {document.read && <Badge>read</Badge>}
          </p>
          <h1 className="type-heading-xl text-strong wrap-anywhere">
            {rendered?.display ?? document.display}
          </h1>
        </div>
        <WalletMenu />
      </header>

      {listed.deprecation !== null && (
        <Notice tone="warning">{deprecationText(listed.deprecation)}</Notice>
      )}
      {listed.paused && (
        <Notice tone="warning">Paused by the registry. No intent of it runs.</Notice>
      )}
      {!document.read && (
        <EarlierIntents
          earlier={props.earlier}
          rendered={plan}
          onAdd={props.onAddIntent}
          onRemoveLast={props.onRemoveLastIntent}
        />
      )}
      <Inputs {...props} />

      {document.read ? <ReadNote /> : <Guarantees {...props} rendered={rendered} />}

      <Implementations {...props} />
      {props.candidates?.some((candidate) => candidate.recipe === "shielded") === true && (
        <PrivacyRing />
      )}
    </section>
  );
}

function Inputs(props: Props) {
  const { document, values, wallets } = props;

  return (
    <Panel className="min-w-0">
      <Card.Title>Inputs</Card.Title>
      <div className="flex min-w-0 flex-col gap-lg">
        {document.inputs.length === 0 && <Quiet>This interface takes no inputs.</Quiet>}
        {document.inputs.map((input) => (
          <InputField
            key={input.name}
            input={input}
            values={values}
            wallets={wallets}
            suggestions={props.suggestions}
            chaining={props.chaining}
            onChange={props.onValue}
          />
        ))}
        {!document.read && (
          <FeePayerField wallets={wallets} value={props.feePayer} onChange={props.onFeePayer} />
        )}
      </div>
    </Panel>
  );
}

/// A read moves nothing, so it has no guarantees to show.
function ReadNote() {
  return (
    <Panel>
      <Card.Title>Read</Card.Title>
      <Card.Description>
        This interface reads chain state and builds no transaction. Nothing signs it, and its
        outputs prove nothing onchain. A transaction that uses them bounds its amounts with its own
        guarantees.
      </Card.Description>
    </Panel>
  );
}

/// The interface's guarantees, which every implementation keeps, then what the selected
/// implementation adds. An implementation can add guarantees and never remove one. Once the service
/// plans the request, its sentences replace the checks.
function Guarantees({
  document,
  implementation,
  rendered,
}: Props & { rendered: RenderedIntent | null }) {
  const read = useImplementationVersion(implementation?.id ?? null, implementation?.shown ?? null);
  const added = (read.data?.document.postConditions ?? []).map(checkText);
  const planned = rendered !== null && rendered.guarantees.length > 0;

  return (
    <Panel className="min-w-0">
      <Card.Title>Guarantees</Card.Title>
      {planned ? (
        <>
          <Card.Description>The service's words for this plan</Card.Description>
          <GuaranteeList conditions={rendered.guarantees} />
        </>
      ) : (
        <GuaranteeList conditions={document.postConditions} />
      )}
      {!planned && implementation !== null && (
        <div className="flex flex-col gap-xs">
          <Card.Description>{implementation.id} adds</Card.Description>
          {added.length === 0 ? (
            <Quiet>nothing beyond the interface's guarantees</Quiet>
          ) : (
            <GuaranteeList conditions={added} />
          )}
        </div>
      )}
    </Panel>
  );
}

function GuaranteeList(props: { conditions: string[] }) {
  if (props.conditions.length === 0) return <Quiet>This interface states no guarantees.</Quiet>;

  return (
    <ul className="flex flex-col gap-xs">
      {props.conditions.map((condition) => (
        <li key={condition} className="flex gap-xs type-body-sm text-strong wrap-anywhere">
          <RiCheckLine aria-hidden className="size-icon-sm shrink-0 text-success" />
          {condition}
        </li>
      ))}
    </ul>
  );
}

function Implementations({ candidates, candidatesFailure, selected, onSelect }: Props) {
  return (
    <Panel className="min-w-0">
      <Card.Group>
        <Card.Title>Implementations</Card.Title>
        <Card.Description>
          The service checks each one's `applies` hints against the inputs.
        </Card.Description>
      </Card.Group>

      {candidatesFailure !== null && (
        <LoadFailure
          what={
            candidatesFailure.error instanceof ServiceError
              ? "The service refused this request:"
              : "The implementations did not load."
          }
          error={candidatesFailure.error}
          onRetry={candidatesFailure.retry}
        />
      )}
      {candidates === null && candidatesFailure === null && <Pending>Checking…</Pending>}
      {candidates?.length === 0 && <Quiet>No implementation of this interface is listed.</Quiet>}

      {candidates !== null && candidates.length > 0 && (
        <Field.Root>
          <RadioGroup
            aria-label="Implementation"
            value={selected?.id ?? null}
            onValueChange={(id) => {
              const candidate = candidates.find((entry) => entry.id === id);
              if (candidate !== undefined) onSelect(candidate);
            }}
          >
            {candidates.map((candidate) => (
              <CandidateRow key={candidate.id} candidate={candidate} />
            ))}
          </RadioGroup>
        </Field.Root>
      )}
    </Panel>
  );
}

function CandidateRow({ candidate }: { candidate: Candidate }) {
  return (
    <Field.Item className="items-start">
      <Radio.Root value={candidate.id}>
        <Radio.Indicator />
      </Radio.Root>
      <div className="flex min-w-0 flex-col gap-2xs">
        <Field.Label className="flex flex-wrap items-center gap-xs">
          <span className="wrap-anywhere">{candidate.id.split("/")[1]}</span>
          <Badge>{candidate.recipe}</Badge>
          {!candidate.approved && <Badge tone="warning">unapproved</Badge>}
          {candidate.deprecation !== null && <Badge>deprecated</Badge>}
          <StatusBadge status={candidate.status} />
        </Field.Label>
        {candidate.reason !== null && (
          <Field.Description className="wrap-anywhere">{candidate.reason}</Field.Description>
        )}
        {candidate.deprecation !== null && (
          <Field.Description>{deprecationText(candidate.deprecation)}</Field.Description>
        )}
      </div>
    </Field.Item>
  );
}

const STATUS_BADGES: Record<CandidateStatus, { label: string; tone: BadgeTone }> = {
  applies: { label: "applies", tone: "success" },
  doesNotApply: { label: "does not apply", tone: "danger" },
  invalidInputs: { label: "invalid inputs", tone: "warning" },
  unknown: { label: "unknown", tone: "neutral" },
};

function StatusBadge({ status }: { status: CandidateStatus }) {
  const badge = STATUS_BADGES[status];

  return <Badge tone={badge.tone}>{badge.label}</Badge>;
}
