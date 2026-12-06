// "Show how this works": one command in four stages, read from the plan, the definitions, the signed
// text and the guarantees, so no action has code here. The wallet acts through a bunker, so stage 4
// states what the bunker and the registry's `check_intent_digest` and `assert_intent` check.

import { RiCheckLine, RiCloseLine, RiCodeSSlashLine, RiShieldLine } from "@remixicon/react";
import type {
  ImplementationDefinition,
  InterfaceDefinition,
  PostCondition,
} from "@sdp/intents-client/service";
import { useQuery } from "@tanstack/react-query";
import { Fragment, type ReactNode, useEffect } from "react";

import { short } from "@/addresses";
import type { WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import { implementationDocument } from "@/devnet/documents";
import { describeUnknown } from "@/devnet/errors";
import type { LandedCommand, LandedRun, ReadyPreview } from "@/Flow";
import { withoutOrganization } from "@/model/actions";
import { relayFee } from "@/model/text-lines";
import {
  appliesText,
  type CoveredGuarantee,
  compactJson,
  coveredGuarantees,
  inputRows,
  type Naming,
} from "@/model/xray";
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
      className="flex w-[min(1320px,calc(100vw-32px))] flex-col gap-6 self-center rounded-[20px] bg-bk-xray-page p-6 text-[14px] leading-[1.5] text-bk-xray-text max-[600px]:p-4"
    >
      <header className="flex flex-wrap items-start justify-between gap-4">
        <div className="flex min-w-0 flex-col gap-2">
          <span className="inline-flex items-center gap-2 self-start rounded-full bg-bk-xray-chosen px-2.5 py-1 font-bk-mono text-[12px] text-bk-mint">
            <RiCodeSSlashLine aria-hidden className="size-3.5" />
            X-ray
          </span>
          <h2 className="m-0 font-bk-display text-[clamp(22px,3vw,32px)] leading-[1.15] font-semibold wrap-anywhere">
            {shown.named(ready.planned.text.display.join("; "))}
          </h2>
          <span className="text-bk-xray-subtle">
            One command, from the words to what the chain enforces.
          </span>
        </div>
        <div className="flex items-center gap-4">
          {landed !== null && landed.signature !== "" && (
            <a
              href={explorerTransaction(landed.signature)}
              className="bk-focus font-bk-mono text-[13px] text-bk-mint"
            >
              Landed {short(landed.signature)}
            </a>
          )}
          <button
            type="button"
            onClick={props.onClose}
            className="bk-focus inline-flex min-h-9 cursor-pointer items-center gap-1.5 rounded-full border border-bk-xray-line px-3 text-[13px] text-bk-xray-text"
          >
            <RiCloseLine aria-hidden className="size-4" />
            Close <kbd className="font-bk-mono text-[11px] text-bk-xray-subtle">Esc</kbd>
          </button>
        </div>
      </header>

      <div className="grid grid-cols-4 gap-4 max-[1100px]:grid-cols-2 max-[700px]:grid-cols-1">
        <Matched shown={shown} />
        <Promised shown={shown} />
        <Signed shown={shown} />
        <Enforced shown={shown} />
      </div>
    </section>
  );
}

function Stage(props: {
  number: number;
  title: string;
  lead: string;
  enforced?: boolean;
  calls: ReactNode;
  children: ReactNode;
}) {
  const tone = props.enforced
    ? "bg-bk-xray-chosen border-bk-xray-chosen-line"
    : "bg-bk-xray-card border-bk-xray-line";

  return (
    <section className={`flex min-w-0 flex-col gap-3.5 rounded-[16px] border p-5 ${tone}`}>
      <div className="flex items-center gap-2.5">
        <span className="flex size-[26px] shrink-0 items-center justify-center rounded-full bg-bk-xray-line font-bk-mono text-[12px] text-bk-mint">
          {props.number}
        </span>
        <h3 className="m-0 text-[16px] font-semibold">{props.title}</h3>
      </div>
      <p className="m-0 text-bk-xray-subtle">{props.lead}</p>
      {props.children}
      <div className="mt-auto flex flex-col gap-2">{props.calls}</div>
    </section>
  );
}

function Well(props: { label: string; chosen?: boolean; children: ReactNode }) {
  const tone = props.chosen
    ? "bg-bk-xray-chosen border border-bk-xray-chosen-line"
    : "bg-bk-xray-well";

  return (
    <div className={`flex min-w-0 flex-col gap-1.5 rounded-[10px] px-3 py-2.5 ${tone}`}>
      <span className="text-[12px] text-bk-xray-subtle">{props.label}</span>
      {props.children}
    </div>
  );
}

function Code(props: { children: string; label?: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      {props.label !== undefined && (
        <span className="text-[12px] text-bk-xray-subtle">
          <Breakable text={props.label} />
        </span>
      )}
      <pre className="m-0 max-h-96 overflow-auto rounded-[10px] bg-bk-xray-well p-3 font-bk-mono text-[11.5px] leading-[1.6] whitespace-pre-wrap text-bk-xray-code wrap-anywhere">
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

/// A service or wallet call, folded until the person opens it.
function Call(props: { call: string; request?: unknown; response?: unknown; note?: string }) {
  return (
    <details className="group rounded-[10px] border border-bk-xray-line px-3 py-2">
      <summary className="bk-focus cursor-pointer font-bk-mono text-[12px] text-bk-mint">
        <Breakable text={props.call} />
      </summary>
      <div className="flex flex-col gap-2 pt-2">
        {props.note !== undefined && (
          <span className="text-[12px] text-bk-xray-subtle">{props.note}</span>
        )}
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

function Matched({ shown }: { shown: Shown }) {
  const { ready, definition } = shown.source;
  const { matched, planned } = ready;
  const rows = inputRows(definition, planned.intent.inputs, shown.naming);
  const path = `/v1/interfaces/${matched.interfaceId}/versions/${matched.version}/matches`;

  return (
    <Stage
      number={1}
      title="The registry matches"
      lead="The words fill the inputs of an interface. Each approved implementation states when it applies."
      calls={
        <Call
          call={`POST ${path}`}
          request={matched.body}
          response={{ implementations: matched.candidates }}
        />
      }
    >
      <Well label="Interface">
        <span className="font-bk-mono text-[13px]">
          <Breakable text={`${definition.id}@${definition.version}`} />
        </span>
      </Well>
      <Well label="Inputs">
        <dl className="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 font-bk-mono text-[12px]">
          {rows.map((row) => (
            <div key={row.name} className="contents">
              <dt className="text-bk-xray-subtle">{row.name}</dt>
              <dd className="m-0 wrap-anywhere">
                {row.value}
                {row.source !== null && <span className="text-bk-mint"> · {row.source}</span>}
              </dd>
            </div>
          ))}
        </dl>
      </Well>
      <Chosen shown={shown} />
    </Stage>
  );
}

function Chosen({ shown }: { shown: Shown }) {
  const { chosen, candidates } = shown.source.ready.matched;
  const applies = shown.implementation?.applies ?? [];
  const others = candidates.filter((candidate) => candidate.approved && candidate.id !== chosen.id);
  const why =
    shown.implementation === undefined
      ? shown.reading
      : applies.length === 0
        ? "It states no applies check, so it applies to any inputs."
        : `Applies because ${applies.map((check) => appliesText(check, shown.naming)).join(", and ")}.`;

  return (
    <Well label="Implementation" chosen>
      <span className="font-bk-mono text-[13px] text-bk-mint">
        <Breakable text={`${chosen.id}@${chosen.version}`} />
      </span>
      <span className="text-[13px]">{why}</span>
      {others.length > 0 && (
        <ul className="m-0 flex list-none flex-col gap-1 p-0 text-[12px] text-bk-xray-subtle">
          {others.map((candidate) => (
            <li key={candidate.id} className="wrap-anywhere">
              <span className="font-bk-mono">{withoutOrganization(candidate.id)}</span>:{" "}
              {candidate.status === "applies"
                ? "also applies"
                : (candidate.failed?.message ?? candidate.reason ?? "does not apply")}
            </li>
          ))}
        </ul>
      )}
    </Well>
  );
}

/// The fields of a document that the stage shows, as the registry stores them.
function promises(document: object, keys: string[]): Record<string, unknown> {
  return Object.fromEntries(Object.entries(document).filter(([key]) => keys.includes(key)));
}

function Promised({ shown }: { shown: Shown }) {
  const { definition } = shown.source;
  const { chosen } = shown.source.ready.matched;
  const { implementation } = shown;
  const documentPath = (kind: string, id: string, version: string) =>
    `GET /v1/${kind}/${id}/versions/${version}`;

  return (
    <Stage
      number={2}
      title="The definition promises"
      lead="The interface states the guarantees. The implementation can add its own, such as the programs that it calls."
      calls={
        <>
          <Call
            call={documentPath("interfaces", definition.id, definition.version)}
            response={definition}
          />
          <Call
            call={documentPath("implementations", chosen.id, chosen.version)}
            response={implementation}
          />
        </>
      }
    >
      <Code label={`${definition.id}@${definition.version}`}>
        {compactJson(promises(definition, ["display", "postConditions"]))}
      </Code>
      <Code label={`${chosen.id}@${chosen.version}`}>
        {implementation === undefined
          ? shown.reading
          : compactJson({ postConditions: implementation.postConditions ?? [] })}
      </Code>
    </Stage>
  );
}

function Signed({ shown }: { shown: Shown }) {
  const { planned } = shown.source.ready;
  const fee = relayFee(planned.text.text);
  const relay =
    fee === null
      ? "A relay pays the network fee."
      : `A relay pays the network fee. The vault pays the relay ${fee} in the same transaction.`;

  return (
    <Stage
      number={3}
      title="You sign the words"
      lead={`Your wallet signs this text, not a transaction. ${relay}`}
      calls={
        <>
          <Call call="POST /v1/intents" request={planned.request} response={planned.answer} />
          <Call
            call="signMessage"
            note="Your wallet signs the text above as UTF-8 bytes. The page checks the signature before it sends it."
          />
        </>
      }
    >
      <Code>{planned.text.text}</Code>
    </Stage>
  );
}

/// The guarantees with the onchain check that covers each, or null when they do not line up with
/// the documents' postconditions.
function guaranteesOf(shown: Shown): CoveredGuarantee[] | null {
  const conditions: PostCondition[] = [
    ...shown.source.definition.postConditions,
    ...(shown.implementation?.postConditions ?? []),
  ];

  return shown.implementation === undefined
    ? null
    : coveredGuarantees(shown.source.ready.guarantees, conditions);
}

function Enforced({ shown }: { shown: Shown }) {
  const { landed, ready } = shown.source;
  const covered = guaranteesOf(shown);
  const continued = {
    progress: ready.planned.answer.progress,
    signatures: [landed?.textSignature ?? "<your wallet's signature of the text>"],
  };
  const sentences = (coverage: CoveredGuarantee["coverage"]) =>
    (covered ?? []).filter((guarantee) => guarantee.coverage === coverage);

  return (
    <Stage
      number={4}
      title="The chain enforces"
      lead="Each check runs onchain, in the transaction that the relay sends."
      enforced
      calls={
        <Call call="POST /v1/intents/continue" request={continued} response={landed?.answer} />
      }
    >
      <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
        <Check held={landed !== null}>
          The bunker checks your wallet's signature over the text, the lane's nonce and the window.
        </Check>
        <Check held={landed !== null}>
          The registry builds the instructions again from the signed intent and the published
          definitions, and refuses any that differ.
          <Guarantees shown={shown} guarantees={sentences("rebuild")} />
        </Check>
        <Check held={landed !== null}>
          Before the vault runs them, the registry records the values that the guarantees bound.
          After, it compares the accounts with that record.
          {covered === null ? (
            <Guarantees shown={shown} guarantees={unaligned(ready.guarantees)} />
          ) : (
            <Guarantees shown={shown} guarantees={sentences("afterRun")} />
          )}
        </Check>
      </ul>
      <div className="flex flex-col gap-1 rounded-[10px] bg-bk-xray-well p-3">
        <span className="text-[12px] text-bk-xray-subtle">If any check fails</span>
        <span>The transaction fails, and none of its instructions take effect.</span>
      </div>
    </Stage>
  );
}

/// Sentences that no postcondition lines up with, shown without a coverage of their own.
function unaligned(sentences: readonly string[]): CoveredGuarantee[] {
  return sentences.map((sentence, condition) => ({ sentence, condition, coverage: "afterRun" }));
}

function Check(props: { held: boolean; children: ReactNode }) {
  const Icon = props.held ? RiCheckLine : RiShieldLine;

  return (
    <li className="flex items-start gap-2.5">
      <Icon aria-hidden className="mt-[3px] size-3.5 shrink-0 text-bk-mint" />
      <div className="flex min-w-0 flex-col gap-1.5">{props.children}</div>
    </li>
  );
}

/// Each guarantee, marked held once the transaction landed, with the amount that the landed
/// outputs report for it.
function Guarantees(props: { shown: Shown; guarantees: CoveredGuarantee[] }) {
  const { landed } = props.shown.source;
  if (props.guarantees.length === 0) return null;

  return (
    <ul className="m-0 flex list-none flex-col gap-1.5 border-s border-bk-xray-chosen-line ps-3 text-[13px] text-bk-xray-code">
      {props.guarantees.map((guarantee) => (
        <li key={guarantee.condition} className="flex flex-col wrap-anywhere">
          <span>
            {props.shown.named(guarantee.sentence)}
            {landed !== null && <span className="text-bk-mint"> · held</span>}
          </span>
          <Measured shown={props.shown} condition={guarantee.condition} />
        </li>
      ))}
    </ul>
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
    <span className="text-bk-mint">
      Received {unitsQuantity(amount.units, amount.decimals)} {name}
    </span>
  );
}
