// "Show how this works": one command in four stages, read from the plan, the definitions, the signed
// text and the guarantees, so no action has code here. The panel sets the dark mode of the design
// system on itself, so it reads the same in both modes.

import { RiCheckLine, RiCloseLine, RiShieldLine } from "@remixicon/react";
import type {
  ImplementationDefinition,
  InterfaceDefinition,
  PostCondition,
} from "@sdp/intents-client/service";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Link } from "@solana/ui/link";
import { useQuery } from "@tanstack/react-query";
import { Fragment, type ReactNode, useEffect } from "react";

import { short } from "@/addresses";
import type { WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import { implementationDocument } from "@/devnet/documents";
import { describeUnknown } from "@/devnet/errors";
import type { LandedCommand, LandedRun, ReadyPreview } from "@/Flow";
import { appliesText, type CoveredGuarantee, coveredGuarantees, type Naming } from "@/model/xray";
import { inputAddresses, namedText, nameText, shownName } from "@/names";
import { shownToken, unitsQuantity } from "@/TokenMark";
import type { Holding } from "@/tokens";

/// One command as the X-ray shows it: its preview, and once it landed, what the run returned.
export interface XRaySource {
  ready: ReadyPreview;
  definition: InterfaceDefinition;
  /// The holdings that name the command's tokens.
  holdings: readonly Holding[];
  landed: (Pick<LandedCommand, "signature" | "received"> & LandedRun) | null;
}

/// What every stage reads: the source, the implementation document once it is read, and the names.
interface Shown {
  source: XRaySource;
  implementation: ImplementationDefinition | undefined;
  /// Why the implementation document has no value yet: the service is reading it, or it failed.
  reading: string;
  naming: Naming;
  named: (text: string) => string;
}

function useShown(source: XRaySource, wallet: WalletState): Shown {
  const { chosen } = source.ready.matched;
  const document = useQuery({
    queryKey: ["implementation document", chosen.id, chosen.version],
    queryFn: () => implementationDocument(chosen.id, chosen.version),
    staleTime: Number.POSITIVE_INFINITY,
  });
  const { holdings, ready } = source;
  const printed = inputAddresses(ready.planned.intent.inputs);

  return {
    source,
    implementation: document.data,
    reading: document.isError
      ? `The service did not give the implementation: ${describeUnknown(document.error)}`
      : "Reading the implementation…",
    naming: {
      name: (address) => nameText(shownName(address, wallet, holdings)),
      decimals: (mint) => shownToken(mint, wallet, holdings, ready.decimals).decimals,
    },
    named: (text) => namedText(text, wallet, holdings, printed),
  };
}

/// Esc closes the X-ray, unless the command bar already used the key.
function useEscape(onClose: () => void) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) onClose();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [onClose]);
}

export function XRay(props: { source: XRaySource; wallet: WalletState; onClose: () => void }) {
  const shown = useShown(props.source, props.wallet);
  const { landed, ready } = props.source;
  useEscape(props.onClose);

  return (
    <section
      aria-label="How this works"
      data-mode="dark"
      className="flex flex-col gap-lg rounded-card bg-page p-xl text-strong shadow-elevation-2 max-sm:p-md"
    >
      <header className="flex flex-wrap items-start justify-between gap-md">
        <div className="flex min-w-0 flex-col gap-xs">
          <Badge size="sm" tone="success" className="self-start">
            X-ray
          </Badge>
          <h2 className="type-heading-lg wrap-anywhere">
            {shown.named(ready.planned.text.display.join("; "))}
          </h2>
        </div>
        <div className="flex items-center gap-md">
          {landed !== null && landed.signature !== "" && (
            <Link href={explorerTransaction(landed.signature)} className="type-mono-sm">
              Landed {short(landed.signature)}
            </Link>
          )}
          <Button
            variant="secondary"
            size="sm"
            startIcon={<RiCloseLine aria-hidden />}
            onMouseDown={(event) => event.preventDefault()}
            onClick={props.onClose}
          >
            Close <kbd className="type-mono-xs text-subtle">Esc</kbd>
          </Button>
        </div>
      </header>

      <ol className="grid gap-md lg:grid-cols-2">
        <IntentStage shown={shown} />
        <Matched shown={shown} />
        <Signed shown={shown} />
        <Enforced shown={shown} />
      </ol>
    </section>
  );
}

function Stage(props: { number: number; lead: string; calls?: ReactNode; children: ReactNode }) {
  return (
    <li className="flex min-w-0 flex-col gap-sm rounded-lg bg-elevated p-lg max-sm:p-md">
      <div className="flex items-start gap-sm">
        <span className="flex size-control-2xs shrink-0 items-center justify-center rounded-full bg-brand-subtle type-mono-xs text-brand">
          {props.number}
        </span>
        <h3 className="type-body-md-strong">{props.lead}</h3>
      </div>
      {props.children}
      {props.calls !== undefined && (
        <div className="mt-auto flex flex-col gap-xs">{props.calls}</div>
      )}
    </li>
  );
}

function Code(props: { children: string; label?: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      {props.label !== undefined && <span className="type-body-xs text-subtle">{props.label}</span>}
      <pre className="max-h-96 overflow-auto rounded-item bg-sunken p-sm type-mono-xs whitespace-pre-wrap text-strong wrap-anywhere">
        {props.children}
      </pre>
    </div>
  );
}

/// An id or a path, which breaks after a dot or a slash of its name, and before its version.
function Breakable(props: { text: string }) {
  const [name = "", version] = props.text.split("@");
  const parts = name.split(/(?<=[./])/);

  return (
    <>
      {parts.map((part, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed text.
        <Fragment key={index}>
          {part}
          <wbr />
        </Fragment>
      ))}
      {version !== undefined && <span className="whitespace-nowrap">@{version}</span>}
    </>
  );
}

/// A service call, folded until the person opens it.
function Call(props: { call: string; request?: unknown; response?: unknown }) {
  return (
    <details className="rounded-item border border-default px-sm py-xs">
      <summary className="cursor-pointer type-mono-xs text-brand">
        <Breakable text={props.call} />
      </summary>
      <div className="flex flex-col gap-xs pt-xs">
        {props.request !== undefined && (
          <Code label="Request">{JSON.stringify(props.request, null, 2)}</Code>
        )}
        {props.response !== undefined && (
          <Code label="Response">{JSON.stringify(props.response, null, 2)}</Code>
        )}
      </div>
    </details>
  );
}

function IntentStage({ shown }: { shown: Shown }) {
  const { planned } = shown.source.ready;

  return (
    <Stage
      number={1}
      lead="This is the intent."
      calls={<Call call="POST /v1/intents" request={planned.request} response={planned.answer} />}
    >
      <Code>{JSON.stringify(planned.intent, null, 2)}</Code>
    </Stage>
  );
}

function Matched({ shown }: { shown: Shown }) {
  const { matched } = shown.source.ready;
  const { chosen } = matched;
  const applies = shown.implementation?.applies ?? [];
  const why =
    shown.implementation === undefined
      ? shown.reading
      : applies.length === 0
        ? "It applies to any inputs."
        : `It applies because ${applies.map((check) => appliesText(check, shown.naming)).join(", and ")}.`;

  return (
    <Stage
      number={2}
      lead="The registry matches it to an implementation."
      calls={
        <>
          <Call
            call={`POST /v1/interfaces/${matched.interfaceId}/versions/${matched.version}/matches`}
            request={matched.body}
            response={{ implementations: matched.candidates }}
          />
          <Call
            call={`GET /v1/implementations/${chosen.id}/versions/${chosen.version}`}
            response={shown.implementation}
          />
        </>
      }
    >
      <div className="flex min-w-0 flex-col gap-2xs rounded-item border border-brand bg-brand-subtle p-sm">
        <span className="type-mono-sm text-brand">
          <Breakable text={`${chosen.id}@${chosen.version}`} />
        </span>
        <span className="type-body-sm">{why}</span>
      </div>
    </Stage>
  );
}

function Signed({ shown }: { shown: Shown }) {
  return (
    <Stage number={3} lead="It renders as the message you sign.">
      <Code>{shown.source.ready.planned.text.text}</Code>
    </Stage>
  );
}

/// The guarantees with the onchain check that covers each, or each sentence alone when they do not
/// line up with the documents' postconditions.
function guaranteesOf(shown: Shown): CoveredGuarantee[] {
  const conditions: PostCondition[] = [
    ...shown.source.definition.postConditions,
    ...(shown.implementation?.postConditions ?? []),
  ];
  const { guarantees } = shown.source.ready;
  const covered =
    shown.implementation === undefined ? null : coveredGuarantees(guarantees, conditions);

  return (
    covered ??
    guarantees.map((sentence, condition) => ({ sentence, condition, coverage: "afterRun" }))
  );
}

function Enforced({ shown }: { shown: Shown }) {
  const { landed, ready } = shown.source;
  const continued = {
    progress: ready.planned.answer.progress,
    signatures: [landed?.textSignature ?? "<your wallet's signature of the text>"],
  };
  const Icon = landed === null ? RiShieldLine : RiCheckLine;

  return (
    <Stage
      number={4}
      lead="The chain rebuilds the transaction and checks the guarantees."
      calls={
        <Call call="POST /v1/intents/continue" request={continued} response={landed?.answer} />
      }
    >
      <ul className="flex flex-col gap-xs">
        {guaranteesOf(shown).map((guarantee) => (
          <li key={guarantee.condition} className="flex items-start gap-xs type-body-sm">
            <Icon aria-hidden className="mt-0.5 size-icon-xs shrink-0 text-success" />
            <span className="flex min-w-0 flex-col wrap-anywhere">
              <span>
                {shown.named(guarantee.sentence)}
                {landed !== null && <span className="text-success"> · held</span>}
              </span>
              <Measured shown={shown} condition={guarantee.condition} />
            </span>
          </li>
        ))}
      </ul>
    </Stage>
  );
}

function Measured(props: { shown: Shown; condition: number }) {
  const received = props.shown.source.landed?.received.find(
    (entry) => entry.movement.condition === props.condition
  );
  if (received === undefined) return null;

  const { amount } = received;
  const name = props.shown.naming.name(amount.mint);
  return (
    <span className="text-success">
      Received {unitsQuantity(amount.units, amount.decimals)} {name}
    </span>
  );
}
