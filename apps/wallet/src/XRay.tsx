// "Show how this works": one command in three stages, read from the plan, the signed text and the
// guarantees, so no action has code here. The panel sets the dark mode of the design system on
// itself, so it reads the same in both modes.

import { RiCheckLine, RiCloseLine, RiShieldLine } from "@remixicon/react";
import { short } from "@sdp/intents-command/model/addresses";
import type { Holding } from "@sdp/intents-command/model/holdings";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Link } from "@solana/ui/link";
import { Fragment, type ReactNode, useEffect } from "react";

import type { WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import type { LandedCommand, LandedRun, ReadyPreview } from "@/Flow";
import { inputAddresses, namedText, nameText, shownName } from "@/names";
import { shownToken, unitsQuantity } from "@/TokenMark";

/// One command as the X-ray shows it: its preview, and once it landed, what the run returned.
export interface XRaySource {
  ready: ReadyPreview;
  /// The holdings that name the command's tokens.
  holdings: readonly Holding[];
  landed: (Pick<LandedCommand, "signature" | "received"> & LandedRun) | null;
}

/// How the X-ray names an address, and the decimals of a mint when the page knows them.
interface Naming {
  name: (address: string) => string;
  decimals: (mint: string) => number | null;
}

/// What every stage reads: the source and the names.
interface Shown {
  source: XRaySource;
  naming: Naming;
  named: (text: string) => string;
}

function useShown(source: XRaySource, wallet: WalletState): Shown {
  const { holdings, ready } = source;
  const printed = inputAddresses(ready.planned.intent.inputs);

  return {
    source,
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

      <ol className="grid gap-md lg:grid-cols-3">
        <IntentStage shown={shown} />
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

/// The implementation is chosen before the intent is built, so its calls fold under the intent.
function IntentStage({ shown }: { shown: Shown }) {
  const { planned } = shown.source.ready;

  return (
    <Stage
      number={1}
      lead="Form your intent and post it."
      calls={<Call call="POST /v1/intents" request={planned.request} response={planned.answer} />}
    >
      <Code>{JSON.stringify(planned.intent, null, 2)}</Code>
    </Stage>
  );
}

function Signed({ shown }: { shown: Shown }) {
  const { planned } = shown.source.ready;

  return (
    <Stage number={2} lead="Sign a human-readable form of it.">
      <Code>{planned.text.text}</Code>
    </Stage>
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
      number={3}
      lead="The service turns the intent and your signature into a transaction, and Kora relays it."
      calls={
        <Call call="POST /v1/intents/continue" request={continued} response={landed?.answer} />
      }
    >
      <span className="type-body-xs text-subtle">Checked onchain</span>
      <ul className="flex flex-col gap-xs">
        {ready.guarantees.map((sentence, condition) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: a guarantee's index is its postcondition's.
          <li key={condition} className="flex items-start gap-xs type-body-sm">
            <Icon aria-hidden className="mt-0.5 size-icon-xs shrink-0 text-success" />
            <span className="flex min-w-0 flex-col wrap-anywhere">
              <span>
                {shown.named(sentence)}
                {landed !== null && <span className="text-success"> · held</span>}
              </span>
              <Measured shown={shown} condition={condition} />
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
