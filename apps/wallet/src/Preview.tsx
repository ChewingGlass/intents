// The preview under the bar, for every action: what the vault gives and gets by the interface's flow
// checks, the guarantees that the chain enforces, and the exact text that the owner signs. The
// command is edited in the bar, so the preview holds no form.

import type { CommandContext } from "@intents/command/context";
import { implementationName } from "@intents/command/model/actions";
import { displayTitle } from "@intents/command/model/display-words";
import type { Holding } from "@intents/command/model/holdings";
import { capitalized } from "@intents/command/model/inputs";
import { withoutVersion } from "@intents/command/model/offered";
import type { Parsed } from "@intents/command/parse";
import { sentUnits, vaultCommand } from "@intents/command/sends";
import {
  RiAddLine,
  RiCheckLine,
  RiCodeSSlashLine,
  RiScan2Line,
  RiShieldCheckLine,
} from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { type ReactNode, useId, useState } from "react";
import { DelayNotice } from "@/DelayNotice";
import type { WalletState } from "@/data";
import { useRentExemption } from "@/devnet/queries";
import { actionDisplay } from "@/model/action-display";
import { actionWarning } from "@/model/action-warning";
import { alsoRunsNotes } from "@/model/also-runs";
import { configProposalWarning } from "@/model/config-proposal";
import { typedTitle } from "@/model/display-title";
import type { Bound, Movement } from "@/model/movements";
import { namedMultisig, namedProposal } from "@/model/named-proposal";
import { netMovements } from "@/model/plan-net";
import type { PlanStep } from "@/model/plan-steps";
import { guardOnLine } from "@/model/scope-notes";
import { relayFee, rentCap, validUntil } from "@/model/text-lines";
import {
  GUARD_ACCOUNT_MIN_BYTES,
  proposeWarning,
  solUnits,
  vaultShortfall,
} from "@/model/vault-funding";
import { namedText, type ShownName, shownName } from "@/names";
import { OneWayNotice } from "@/OneWayWarning";
import { Panel } from "@/Panel";
import { PreviewNotices } from "@/PreviewNotices";
import { ProposalEffect } from "@/ProposalWords";
import { SourceVerifiedBadge, type VerifiedSource } from "@/SourceVerifiedBadge";
import { SOL_MINT } from "@/tokens";
import { TOUCH_BUTTON } from "@/touch";
import { ChainedAmounts } from "./EarlierSteps";
import type { Flow, Preview } from "./Flow";
import { useKeyboardHints } from "./media";
import { SignButton } from "./SignButton";
import { TextBox } from "./SignedText";
import { Named, type ShownToken, shownToken, TokenMark, unitsQuantity } from "./TokenMark";
import { RefreshButton, RefreshedChanges, ValidityNote } from "./Validity";

type Ready = Extract<Preview, { kind: "ready" }>;

/// On a phone the preview's text buttons stand at the start of their own lines, so each one's icon
/// lines up with the text above it, as `trim="start"` does.
const PHONE_TRIM_START = "max-md:ms-[calc(-1*var(--btn-pad))]";

const DIRECTION = { gives: "You give at most", gets: "You get at least" };

interface Row {
  /// The step's label, or `null` in a plan of one step.
  step: string | null;
  movement: Movement;
  token: ShownToken;
  quantity: string;
  name: ShownName;
}

export function boundQuantity(bound: Bound, token: ShownToken): string {
  return bound.kind === "decimal"
    ? bound.text
    : unitsQuantity(bound.units, bound.decimals ?? token.decimals);
}

/// What the plan moves for the vault, as rows. A movement without a known mint or bound shows no row.
function rowsOf(ready: Ready, parsed: Parsed, context: CommandContext<WalletState>): Row[] {
  const holdings = [...parsed.acting.holdings, ...ready.added];
  const grouped = ready.steps.length > 1;

  return netMovements(ready.steps, ready.planned.preview.chained).flatMap(({ step, movement }) => {
    const { mint, bound } = movement;
    if (mint === null || bound === null) return [];

    const token = shownToken(mint, context.wallet, holdings, ready.decimals);
    return [
      {
        step: grouped ? `Step ${step + 1}` : null,
        movement,
        token,
        quantity: boundQuantity(bound, token),
        name: shownName(mint, context.wallet, holdings),
      },
    ];
  });
}

function GiveGet(props: { rows: Row[] }) {
  return (
    <List.Root aria-label="What the vault gives and gets" className="min-w-0">
      {props.rows.map((row, position) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: two steps can move one mint the same way.
        <List.Item key={position}>
          <List.Media>
            <TokenMark token={row.token} size="md" />
          </List.Media>
          <List.Content>
            <List.Description>
              {[row.step ?? [], DIRECTION[row.movement.direction]].flat().join(" · ")}
            </List.Description>
            <List.Title className="type-body-lg-strong wrap-anywhere max-md:whitespace-normal">
              {row.quantity} <Named name={row.name} />
            </List.Title>
          </List.Content>
        </List.Item>
      ))}
    </List.Root>
  );
}

/// A guarantee that states a number, such as "at most 1 SOL". It shows in the strong style, so a
/// person scans the bounds first. The standing guarantees show in the regular style.
const BOUND = /\bat (most|least)\b/i;

function Guarantees(props: { guarantees: readonly string[]; named: (text: string) => string }) {
  return (
    <ul className="flex flex-col gap-sm">
      {[...new Set(props.guarantees)].map((guarantee) => (
        <li
          key={guarantee}
          className={`flex items-start gap-xs text-strong ${BOUND.test(guarantee) ? "type-body-sm-strong" : "type-body-sm"}`}
        >
          <RiCheckLine className="size-icon-sm shrink-0 text-success" aria-hidden />
          <span className="cap-trim min-w-0 wrap-anywhere">{props.named(guarantee)}</span>
        </li>
      ))}
    </ul>
  );
}

/// The registry's guarantees, rendered from the reviewed intent. Each step checks its own when it
/// runs, so a plan of several steps shows them under their step.
function Enforced(props: {
  steps: readonly PlanStep[];
  commands: readonly string[];
  named: (text: string) => string;
}) {
  const grouped = props.steps.length > 1;
  const headingId = useId();

  return (
    <section aria-labelledby={headingId} className="flex min-w-0 flex-col gap-xs">
      <h3 id={headingId} className="flex items-center gap-2xs type-body-sm-strong text-strong">
        <RiShieldCheckLine aria-hidden className="size-icon-sm text-success" />
        Enforced onchain
      </h3>
      {!grouped && <Guarantees guarantees={props.steps[0]?.guarantees ?? []} named={props.named} />}
      {grouped &&
        props.steps.map((step, position) => {
          const title = [`Step ${position + 1}`, props.commands[position] ?? []].flat().join(" · ");
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: a step's position in the plan is its identity.
            <section key={position} aria-label={title} className="flex min-w-0 flex-col gap-xs">
              <span className="type-body-xs-strong text-subtle wrap-anywhere">{title}</span>
              <Guarantees guarantees={step.guarantees} named={props.named} />
            </section>
          );
        })}
    </section>
  );
}

/// A fact of the preview's foot, and the verified build of the step's builder when it has one.
interface Fact {
  text: string;
  verified: VerifiedSource | null;
}

/// The verified build of the builder of `implementation`, or `null` for any other status.
function verifiedSource(ready: Ready, implementation: string): VerifiedSource | null {
  const step = ready.planned.preview.builders.find(
    (builder) => withoutVersion(builder.implementation) === withoutVersion(implementation)
  );
  const status = step?.builder.verifiedBuild;

  return status?.status === "verified" ? status : null;
}

/// The notes of the text's scope change, with the rent of a guard that the text turns on.
function scopeLines(ready: Ready): string[] {
  const scope = ready.planned.scope;
  if (scope === undefined) return [];

  const guard = scope.turnsGuardOn ? [guardOnLine(rentCap(ready.planned.text.text))] : [];

  return [...scope.lines, ...guard];
}

/// The relay's fee and the window that the text states, and the implementation that runs it. Two
/// steps of one implementation name it once.
function metaFacts(ready: Ready): Fact[] {
  const { text } = ready.planned.text;
  const fee = relayFee(text);
  const rent = rentCap(text);
  const until = validUntil(text);
  const terms = [
    fee === null ? "" : `Relay fee ${fee}`,
    rent === null ? "" : `Rent up to ${rent}`,
    until === null ? "" : `Valid until ${until}`,
  ].filter((part) => part !== "");
  const implementations = ready.planned.intents.map((intent) => ({
    text: capitalized(
      implementationName(withoutVersion(intent.implementation), withoutVersion(intent.interface))
    ),
    verified: verifiedSource(ready, intent.implementation),
  }));

  return [
    ...terms.map((term) => ({ text: term, verified: null })),
    ...implementations.filter(
      (fact, position) =>
        implementations.findIndex((other) => other.text === fact.text) === position
    ),
  ];
}

/// Each fact is one item, so a narrow screen wraps between facts and not inside a run-on line. On a
/// phone a dot parts the facts, so they read as one line.
function MetaFacts(props: { ready: Ready }) {
  return (
    <ul
      aria-label="Fees and terms"
      className="flex flex-wrap gap-x-md gap-y-2xs max-md:gap-x-2xs max-md:gap-y-0"
    >
      {metaFacts(props.ready).map((fact) => (
        <li
          key={fact.text}
          className="flex min-w-0 items-center gap-2xs type-body-xs text-subtle wrap-anywhere max-md:not-last:after:ms-2xs max-md:not-last:after:content-['·']"
        >
          {fact.text}
          {fact.verified !== null && <SourceVerifiedBadge status={fact.verified} />}
        </li>
      ))}
    </ul>
  );
}

/// A proposal whose multisig vault holds too little SOL to execute it. The proposal still lands,
/// because the vault can receive SOL before the execution.
function proposalWarning(
  parsed: Parsed,
  context: CommandContext<WalletState>,
  guardRent: bigint | undefined
): string | null {
  const command = vaultCommand(parsed);
  if (command === null || guardRent === undefined) return null;

  const sent = sentUnits(command, context, SOL_MINT);
  const shortfall = vaultShortfall(solUnits(command.acting.holdings), guardRent, sent);
  return shortfall === null ? null : proposeWarning(shortfall);
}

/// What the shown command says about a multisig: the proposal that it acts on, and why a proposed
/// change cannot execute.
function MultisigNotes(props: { ready: Ready; parsed: Parsed; wallet: WalletState }) {
  const definition = props.parsed.action?.definition;
  const inputs = props.ready.planned.intents.at(-1)?.inputs;
  if (definition === undefined || inputs === undefined) return null;

  const multisig = namedMultisig(definition, inputs, props.wallet.multisigs);
  const named = namedProposal(definition, inputs, multisig);
  const warning = multisig === null ? null : configProposalWarning(definition.id, inputs, multisig);

  return (
    <>
      {named !== null && <ProposalEffect named={named} multisig={multisig} wallet={props.wallet} />}
      {warning !== null && <p className="type-body-xs text-danger">{warning}</p>}
    </>
  );
}

/// What each step does that its text does not say.
function StepWarnings(props: { ready: Ready; holdings: readonly Holding[] }) {
  const warnings = props.ready.planned.intents.flatMap(
    (intent) => actionWarning(withoutVersion(intent.interface), intent.inputs, props.holdings) ?? []
  );

  return warnings.map((warning) => (
    <p key={warning} className="type-body-xs text-danger">
      {warning}
    </p>
  ));
}

/// The displays that the title reads. A text that starts the wait of an action names that action,
/// which the service has not planned yet.
function shownDisplays(ready: Ready, parsed: Parsed): readonly string[] {
  const { delayed } = ready.planned;
  const definition = parsed.action?.definition;
  const inputs = delayed?.intents.at(-1)?.inputs;
  if (definition === undefined || inputs === undefined) return ready.planned.text.display;

  return [actionDisplay(definition, inputs)];
}

const shownIntents = (ready: Ready) => ready.planned.delayed?.intents ?? ready.planned.intents;

export function CommandPreview(props: {
  parsed: Parsed;
  flow: Flow;
  context: CommandContext<WalletState>;
  xray: boolean;
  onXRay: () => void;
  /// The command of each step of the plan, as the person typed it.
  commands: readonly string[];
  /// Starts a next step in the same plan, or `null` when the plan cannot take one, as on a multisig.
  onNextStep: (() => void) | null;
  /// The offer to name the addresses that the text prints in full.
  names?: ReactNode;
}) {
  const [textShown, setTextShown] = useState(false);
  const guardRent = useRentExemption(GUARD_ACCOUNT_MIN_BYTES).data;
  const { preview, phase } = props.flow;
  if (preview.kind !== "ready") return null;

  const rows = rowsOf(preview, props.parsed, props.context);
  const warning = proposalWarning(props.parsed, props.context, guardRent);
  const { wallet } = props.context;
  const named = (text: string) => namedText(text, wallet, props.parsed.acting.holdings);
  const chains = preview.planned.preview.chained.some((inputs) => inputs.length > 0);
  const moves = rows.length > 0 || chains;
  const title = named(
    typedTitle(displayTitle(shownDisplays(preview, props.parsed)), shownIntents(preview), wallet)
  );

  return (
    <Panel
      variant="elevated"
      size="sm"
      className="max-md:gap-md"
      render={<section aria-label="Preview" />}
    >
      <Card.Row className="flex-wrap max-md:flex-col max-md:gap-0">
        <Card.Title className="wrap-anywhere">{title}</Card.Title>
        <XRayToggle
          open={props.xray}
          onToggle={props.onXRay}
          className={`max-md:me-0 ${PHONE_TRIM_START}`}
        />
      </Card.Row>

      <DelayNotice planned={preview.planned} action={title} />

      {props.names}

      <MultisigNotes ready={preview} parsed={props.parsed} wallet={wallet} />

      <StepWarnings ready={preview} holdings={props.parsed.acting.holdings} />

      {preview.planned.oneWay !== undefined && <OneWayNotice change={preview.planned.oneWay} />}

      <PreviewNotices
        facts={preview.planned.preview}
        notes={[...scopeLines(preview), ...alsoRunsNotes(preview.planned.preview.alsoRuns)]}
        dangers={preview.planned.dangers ?? []}
      />

      <div className={`grid items-start gap-lg max-md:gap-sm ${moves ? "md:grid-cols-2" : ""}`}>
        {moves && (
          <div className="flex min-w-0 flex-col gap-md max-md:-my-xs max-md:gap-0">
            {rows.length > 0 && <GiveGet rows={rows} />}
            {chains && <ChainedAmounts ready={preview} context={props.context} />}
          </div>
        )}
        <Enforced steps={preview.steps} commands={props.commands} named={named} />
      </div>

      {warning !== null && <p className="type-body-xs text-danger">{warning}</p>}

      <RefreshedChanges changes={props.flow.changes} />

      {!/^[\x20-\x7e\n]*$/.test(preview.planned.text.text) && (
        <p className="type-body-xs text-subtle">
          This message has characters that a hardware wallet cannot show, so it shows only a hash.
          Read the message here before you sign.
        </p>
      )}

      {textShown && (
        <div className="flex flex-col gap-xs">
          <span className="type-body-xs-strong text-subtle">
            {phase === "draft" ? "You sign" : "You signed"}
          </span>
          <TextBox text={preview.planned.text.text} />
        </div>
      )}

      <div className="flex flex-wrap items-center gap-x-md gap-y-2xs max-md:flex-col max-md:items-start max-md:gap-0">
        <Button
          variant="ghost"
          size="sm"
          trim="start"
          aria-expanded={textShown}
          startIcon={<RiCodeSSlashLine aria-hidden />}
          className={TOUCH_BUTTON}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => setTextShown(!textShown)}
        >
          {textShown ? "Hide exactly what you sign" : "Show exactly what you sign"}
        </Button>
        {props.onNextStep !== null && (
          <Button
            variant="ghost"
            size="sm"
            startIcon={<RiAddLine aria-hidden />}
            className={`${TOUCH_BUTTON} ${PHONE_TRIM_START}`}
            onClick={props.onNextStep}
          >
            Add a next step
          </Button>
        )}
      </div>

      <MetaFacts ready={preview} />

      <SignRow flow={props.flow} xray={props.xray} />
    </Panel>
  );
}

/// The validity and the Sign button at the foot of the preview. On a phone the button takes the
/// width that the countdown leaves, so the thumb reaches it.
function SignRow(props: { flow: Flow; xray: boolean }) {
  const hints = useKeyboardHints();
  const { phase, validity } = props.flow;
  if (phase !== "draft" && validity === null) return null;

  return (
    <div className="flex flex-wrap items-center justify-end gap-x-md gap-y-xs pt-xs">
      {hints && (
        <span className="me-auto type-body-xs text-subtle max-md:hidden">
          <Key>Enter</Key> signs · <Key>Esc</Key> {props.xray ? "closes the X-ray" : "clears"}
        </span>
      )}
      {validity !== null && <ValidityNote validity={validity} />}
      {validity?.kind === "expired" && <RefreshButton onRefresh={props.flow.refresh} />}
      {phase === "draft" && (
        <SignButton
          flow={props.flow}
          ready
          compact={false}
          className="max-md:min-w-40 max-md:flex-1"
        />
      )}
    </div>
  );
}

/// Opens the X-ray of the command, or closes it. It keeps the focus in the command bar.
export function XRayToggle(props: { open: boolean; onToggle: () => void; className?: string }) {
  return (
    <Button
      variant="ghost"
      size="sm"
      trim="end"
      aria-expanded={props.open}
      startIcon={<RiScan2Line aria-hidden />}
      className={`${TOUCH_BUTTON} ${props.className ?? ""}`}
      onMouseDown={(event) => event.preventDefault()}
      onClick={props.onToggle}
    >
      {props.open ? "Hide how this works" : "Show how this works"}
    </Button>
  );
}

function Key(props: { children: string }) {
  return (
    <kbd className="rounded-xs border border-default px-1 type-body-xs text-subtle">
      {props.children}
    </kbd>
  );
}
