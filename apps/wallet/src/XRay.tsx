// "Show how this works": one command in three stages, read from the plan, the signed text and the
// guarantees, so no action has code here. The panel sets the dark mode of the design system on
// itself, so it reads the same in both modes.

import { short } from "@intents/command/model/addresses";
import { displayTitle } from "@intents/command/model/display-words";
import type { Holding } from "@intents/command/model/holdings";
import { RiCheckLine, RiCloseLine, RiShieldLine } from "@remixicon/react";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Link } from "@solana/ui/link";
import { Tabs } from "@solana/ui/tabs";
import { useEffect, useState } from "react";

import type { WalletState } from "@/data";
import { explorerTransaction } from "@/devnet/config";
import type { LandedCommand, LandedRun, ReadyPreview } from "@/Flow";
import { useKeyboardHints } from "@/media";
import { inputAddresses, namedText, nameText, shownName } from "@/names";
import { shownToken, unitsQuantity } from "@/TokenMark";
import { AnyWallet } from "@/XRayAnyWallet";
import { XRayBuilders } from "@/XRayBuilders";
import { Call, Code, Stage } from "@/XRayParts";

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
  const printed = ready.planned.intents.flatMap(({ inputs }) => inputAddresses(inputs));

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
  const [view, setView] = useState<"vector" | "anyWallet">("vector");
  const hints = useKeyboardHints();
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
            {shown.named(displayTitle(ready.planned.text.display))}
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
            Close {hints && <kbd className="type-mono-xs text-subtle">Esc</kbd>}
          </Button>
        </div>
      </header>

      <Tabs.Root value={view} onValueChange={setView} variant="pill" size="sm">
        <Tabs.List>
          <Tabs.Tab value="vector">Bunker</Tabs.Tab>
          <Tabs.Tab value="anyWallet">Any wallet</Tabs.Tab>
          <Tabs.Indicator />
        </Tabs.List>
        <Tabs.Panel value="vector">
          <ol className="grid gap-md lg:grid-cols-3">
            <IntentStage shown={shown} />
            <Signed shown={shown} />
            <Enforced shown={shown} />
          </ol>
          <XRayBuilders builders={ready.planned.preview.builders} />
        </Tabs.Panel>
        <Tabs.Panel value="anyWallet">
          <AnyWallet prepared={ready.planned.request} wallet={props.wallet} />
        </Tabs.Panel>
      </Tabs.Root>
    </section>
  );
}

function IntentStage({ shown }: { shown: Shown }) {
  const { planned } = shown.source.ready;
  const { intents } = planned;

  return (
    <Stage
      number={1}
      lead="Form your intent and post it."
      calls={
        <Call
          call="POST /v1/vector-wallets/prepare"
          request={planned.request}
          response={planned.preview}
        />
      }
    >
      <Code>{JSON.stringify(intents.length === 1 ? intents[0] : intents, null, 2)}</Code>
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
  const submitted = {
    preview: ready.planned.preview.preview,
    signature: landed?.textSignature ?? "<your wallet's signature of the text>",
  };
  const Icon = landed === null ? RiShieldLine : RiCheckLine;

  return (
    <Stage
      number={3}
      lead="The service turns the intent and your signature into a transaction, and Kora relays it."
      calls={
        <Call call="POST /v1/vector-wallets/submit" request={submitted} response={landed?.answer} />
      }
    >
      <span className="type-body-xs text-subtle">Checked onchain</span>
      <ul className="flex flex-col gap-xs">
        {ready.steps.flatMap(({ guarantees }, step) =>
          guarantees.map((sentence, condition) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a guarantee's index is its postcondition's.
            <li key={`${step}-${condition}`} className="flex items-start gap-xs type-body-sm">
              <Icon aria-hidden className="mt-0.5 size-icon-xs shrink-0 text-success" />
              <span className="flex min-w-0 flex-col wrap-anywhere">
                <span>
                  {shown.named(sentence)}
                  {landed !== null && <span className="text-success"> · held</span>}
                </span>
                <Measured shown={shown} step={step} condition={condition} />
              </span>
            </li>
          ))
        )}
      </ul>
    </Stage>
  );
}

function Measured(props: { shown: Shown; step: number; condition: number }) {
  const received = props.shown.source.landed?.received.find(
    (entry) => entry.step === props.step && entry.movement.condition === props.condition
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
