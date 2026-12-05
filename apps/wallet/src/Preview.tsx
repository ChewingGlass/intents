// The preview under the bar, for every action: what the vault gives and gets by the interface's flow
// checks, the guarantees that the chain enforces, and the exact text that the owner signs. The
// command is edited in the bar, so the preview holds no form.

import { RiCheckLine, RiCodeSSlashLine, RiScan2Line, RiShieldCheckLine } from "@remixicon/react";
import { useState } from "react";

import type { CommandContext } from "@/command/context";
import type { Parsed } from "@/command/parse";
import { implementationName } from "@/model/actions";
import { capitalized } from "@/model/inputs";
import type { Movement } from "@/model/movements";
import { withoutVersion } from "@/model/offered";
import { relayFee, validMinutes } from "@/model/text-lines";
import { namedText, type ShownName, shownName } from "@/names";
import type { Flow, Preview } from "./Flow";
import { TextBox } from "./SignedText";
import { Named, type ShownToken, shownToken, TokenMark, unitsQuantity } from "./TokenMark";

type Ready = Extract<Preview, { kind: "ready" }>;

const DIRECTION = { gives: "You give at most", gets: "You get at least" };

interface Row {
  movement: Movement;
  token: ShownToken;
  quantity: string;
  name: ShownName;
}

/// The rows whose mint and bound an input holds. A mint that only an output names shows no row.
function rowsOf(ready: Ready, parsed: Parsed, context: CommandContext): Row[] {
  return ready.movements.flatMap((movement) => {
    const { mint, bound } = movement;
    if (mint === null || bound === null) return [];

    const { holdings } = parsed.acting;
    const token = shownToken(mint, context.wallet, holdings, ready.decimals);
    const quantity =
      bound.kind === "decimal" ? bound.text : unitsQuantity(bound.units, token.decimals);
    return [{ movement, token, quantity, name: shownName(mint, context.wallet, holdings) }];
  });
}

function GiveGet(props: { rows: Row[] }) {
  return (
    <div className="flex min-w-0 flex-[1_1_260px] flex-col overflow-hidden rounded-[14px] border border-bk-line">
      {props.rows.map((row, index) => (
        <div
          key={`${row.movement.direction}-${row.movement.mintReference}`}
          className={`flex items-center gap-3 px-4 py-3.5 ${index > 0 ? "border-t border-bk-line" : ""} ${row.movement.direction === "gets" ? "bg-bk-gets" : ""}`}
        >
          <TokenMark token={row.token} />
          <div className="flex min-w-0 flex-col">
            <span className="text-[13px] text-bk-subtle">{DIRECTION[row.movement.direction]}</span>
            <span className="font-bk-display text-[22px] font-bold wrap-anywhere">
              {row.quantity} <Named name={row.name} />
            </span>
          </div>
        </div>
      ))}
    </div>
  );
}

/// The guarantees as the service words them, with the addresses named as the page names them. The
/// transaction fails unless each one holds.
function Enforced(props: { guarantees: string[]; named: (text: string) => string }) {
  return (
    <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-2 rounded-[14px] bg-bk-vault px-4 py-3.5 text-bk-vault-text">
      <div className="flex flex-wrap items-center gap-x-2">
        <RiShieldCheckLine aria-hidden className="size-[18px] text-bk-mint" />
        <span className="font-bold">Enforced onchain</span>
        <span className="text-[13px] text-bk-vault-subtle">or the transaction fails</span>
      </div>
      <ul className="flex flex-col gap-2">
        {props.guarantees.map((guarantee) => (
          <li key={guarantee} className="flex items-start gap-2 text-[13.5px]">
            <RiCheckLine aria-hidden className="mt-[3px] size-[13px] shrink-0 text-bk-mint" />
            <span className="min-w-0 wrap-anywhere">{props.named(guarantee)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

/// The relay's fee and the window that the text states, and the implementation that runs it.
function metaLine(ready: Ready): string {
  const { text } = ready.planned.text;
  const fee = relayFee(text);
  const minutes = validMinutes(text);
  const { intent } = ready.planned;
  const implementation = implementationName(
    withoutVersion(intent.implementation),
    withoutVersion(intent.interface)
  );

  return [
    fee === null ? "" : `Relay fee ${fee}`,
    minutes === null ? "" : `valid ${minutes} ${minutes === 1 ? "minute" : "minutes"}`,
    implementation === "" ? "" : capitalized(implementation),
  ]
    .filter((part) => part !== "")
    .join(" · ");
}

export function CommandPreview(props: {
  parsed: Parsed;
  flow: Flow;
  context: CommandContext;
  developer: boolean;
  xray: boolean;
  onXRay: () => void;
}) {
  const [textShown, setTextShown] = useState(false);
  const { preview, phase } = props.flow;
  if (preview.kind !== "ready") return null;

  const rows = rowsOf(preview, props.parsed, props.context);
  const toggle = textShown ? "Hide exactly what you sign" : "Show exactly what you sign";

  return (
    <section
      aria-label="Preview"
      className="flex flex-col gap-4 rounded-[18px] border border-bk-line bg-bk-surface p-5 max-[600px]:p-4"
    >
      <div className="flex flex-wrap items-start gap-4">
        {rows.length > 0 && <GiveGet rows={rows} />}
        <Enforced
          guarantees={preview.guarantees}
          named={(text) => namedText(text, props.context.wallet, props.parsed.acting.holdings)}
        />
      </div>

      {textShown && (
        <div className="flex flex-col gap-2">
          <span className="text-[13px] font-medium text-bk-subtle">
            {phase === "draft" ? "You sign" : "You signed"}
          </span>
          <TextBox text={preview.planned.text.text} />
          {props.developer && (
            <RegistryEntry
              interface={preview.planned.intent.interface}
              implementation={preview.planned.intent.implementation}
            />
          )}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-x-5 gap-y-2">
        <button
          type="button"
          aria-expanded={textShown}
          className="bk-focus inline-flex min-h-9 cursor-pointer items-center gap-1.5 text-[14px] font-medium text-bk-ink"
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => setTextShown(!textShown)}
        >
          <RiCodeSSlashLine aria-hidden className="size-4" />
          {toggle}
        </button>
        <XRayToggle open={props.xray} onToggle={props.onXRay} />
        <span className="text-[13px] text-bk-subtle">{metaLine(preview)}</span>
        <span className="ms-auto text-[13px] text-bk-subtle max-[600px]:hidden">
          <Key>Enter</Key> signs · <Key>Esc</Key> {props.xray ? "closes the X-ray" : "clears"}
        </span>
      </div>
    </section>
  );
}

/// Opens the X-ray of the command, or closes it. It keeps the focus in the command bar.
export function XRayToggle(props: { open: boolean; onToggle: () => void; tone?: string }) {
  return (
    <button
      type="button"
      aria-expanded={props.open}
      className={`bk-focus inline-flex min-h-9 cursor-pointer items-center gap-1.5 text-[14px] font-medium ${props.tone ?? "text-bk-ink"}`}
      onMouseDown={(event) => event.preventDefault()}
      onClick={props.onToggle}
    >
      <RiScan2Line aria-hidden className="size-4" />
      {props.open ? "Hide how this works" : "Show how this works"}
    </button>
  );
}

function Key(props: { children: string }) {
  return (
    <kbd className="rounded-[5px] border border-bk-line px-1.5 py-0.5 font-bk-mono text-[11px]">
      {props.children}
    </kbd>
  );
}

function RegistryEntry(entry: { interface: string; implementation: string }) {
  return (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 text-[12px]">
      <dt className="text-bk-subtle">Interface</dt>
      <dd className="font-bk-mono break-all">{entry.interface}</dd>
      <dt className="text-bk-subtle">Implementation</dt>
      <dd className="font-bk-mono break-all">{entry.implementation}</dd>
    </dl>
  );
}
