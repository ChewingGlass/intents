import type { GuardTarget } from "@intents/client/vector-create-review";
import { GUARD_WINDOW_SECONDS } from "@intents/client/vector-setup-review";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { Address } from "@solana/ui/address";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Checkbox } from "@solana/ui/checkbox";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { Radio } from "@solana/ui/radio";
import { RadioGroup } from "@solana/ui/radio-group";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { type ComponentProps, useState } from "react";
import { SCOPE_LOCK_LABEL, SCOPE_LOCKS, type ScopeView, scopeKey, useScope } from "@/devnet/scope";
import { type DelayedEdit, pendingChangeKey, rememberDelayedEdit } from "@/devnet/scope-change";
import {
  AGE_BOUNDS_COPY,
  delayedEdit,
  describeEdit,
  draftEdits,
  EMPTY_DRAFT,
  editWarning,
  landScopeAction,
  lockPermits,
  planScopeAction,
  rulesOf,
  rulesProblem,
  type ScopeAction,
  type ScopeDraft,
  type ScopeEdit,
} from "@/devnet/scope-edit";
import { openScopedWallet, type Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { durationText, estimatedText, type SlotTime, useSlotTime } from "@/devnet/version-age";
import { lamportsOf } from "@/model/sol-amount";
import { Panel } from "@/Panel";
import { ActionSources } from "./ActionSources";
import type { Landed } from "./data";
import { PendingScopeChange } from "./ScopeChange";
import { FollowedScope, GuardCoverage, ScopeGuards, ScopeRules, Warning } from "./ScopeSettings";
import { Page } from "./Shell";
import { TextReview } from "./TextReview";
import { TransactionFailure } from "./TransactionFailure";

const hours = (count: number) => (count === 1 ? "1 hour" : `${count} hours`);

/// The account's scope: the rules that its intents must match, the lock on changing them, the
/// guards and the scope that it follows. Each action is one text that the owner reviews and signs.
/// The authority of an own scope is the bunker, so the owner edits it, until the bunker moves the
/// authority to another account.
export function ScopePage(props: {
  sources: ComponentProps<typeof ActionSources>;
  onLanded: (landed: Landed) => void;
  onOpened: (session: Session) => void;
}) {
  const session = useSession();
  const scope = useScope(session);

  if (scope === undefined)
    return (
      <Page title="Scope" description="Reading it from devnet…">
        {null}
      </Page>
    );

  return (
    <Page title="Scope" description="The intents that this bunker runs.">
      <CurrentScope scope={scope} />
      <WaitingChange scope={scope} onLanded={props.onLanded} />
      <EditScope scope={scope} onLanded={props.onLanded} />
      <NewScopedWallet onLanded={props.onLanded} onOpened={props.onOpened} />
      <ActionSources {...props.sources} />
    </Page>
  );
}

function CurrentScope(props: { scope: ScopeView }) {
  const { scope } = props;
  const session = useSession();
  const slotTime = useSlotTime();

  return (
    <Panel size="sm" className="min-w-0">
      <div className="flex items-center gap-2xs">
        <Card.Description>Scope</Card.Description>
        <Badge tone="success">Own scope</Badge>
        <Badge tone="neutral">{SCOPE_LOCK_LABEL[scope.lock]}</Badge>
        {scope.guards.length > 0 && <Badge tone="info">Guarded</Badge>}
      </div>
      <Card.Description className="wrap-anywhere">
        Scope <Address value={scope.address} />. Governed by{" "}
        {scope.authority === session.wallet.vault ? (
          "this bunker"
        ) : (
          <Address value={scope.authority} />
        )}
        . A signed text stays valid for {scope.maximumAge} seconds at most.
        {scope.loosenDelayHours > 0 &&
          ` A change that lets the bunker do more waits ${hours(scope.loosenDelayHours)}.`}
        {scope.minimumVersionAgeSeconds > 0n &&
          ` A new version waits ${durationText(Number(scope.minimumVersionAgeSeconds))} before the bunker uses it.`}
        {scope.minimumBuilderAgeSlots > 0n &&
          slotTime !== undefined &&
          ` A builder update waits ${scope.minimumBuilderAgeSlots} slots, ${estimatedText(scope.minimumBuilderAgeSlots, slotTime)}.`}
      </Card.Description>
      <ScopeRules label="Scope rules" scope={scope} />
      {scope.follows !== null && (
        <Card.Description className="wrap-anywhere">
          Follows <Address value={scope.follows} />. The registry enforces the rules, limits and
          guards of that scope instead of these.
        </Card.Description>
      )}
      <ScopeGuards label="Scope guards" scope={scope} />
      {scope.follows !== null && <FollowedScope address={scope.follows} />}
    </Panel>
  );
}

/// The review of `action`. `session` acts as another account than the page's.
function Review(props: {
  action: ScopeAction;
  landed: string;
  session?: Session;
  /// The edit of `action` that the scope's delay holds back.
  delayed?: DelayedEdit | null;
  onDone: () => void;
  onCancel: () => void;
  onLanded: (landed: Landed) => void;
}) {
  const current = useSession();
  const session = props.session ?? current;
  const queryClient = useQueryClient();
  const scope = session.wallet.scope.address;
  const rememberChange = async () => {
    if (props.delayed != null) await rememberDelayedEdit(scope, props.delayed);

    await queryClient.invalidateQueries({ queryKey: pendingChangeKey(scope) });
  };

  return (
    <TextReview
      queryKey={["scope-review", session.wallet.address, JSON.stringify(props.action)]}
      plan={async () => ({
        planned: await planScopeAction(session, props.action),
        lead: "You sign this text.",
        landed: props.landed,
      })}
      land={(planned) => landScopeAction(session, planned)}
      refusedLead="The change cannot run: "
      failedLead="The scope change failed: "
      onCancel={props.onCancel}
      onLanded={(landed) => {
        props.onLanded(landed);
        void queryClient.invalidateQueries({ queryKey: scopeKey(scope) });
        void queryClient.invalidateQueries({ queryKey: ["plan"] });
        void rememberChange();
        props.onDone();
      }}
    />
  );
}

/// The change that waits for the delay, and the review of the text that finishes or cancels it.
function WaitingChange(props: { scope: ScopeView; onLanded: (landed: Landed) => void }) {
  const { scope } = props;
  const session = useSession();
  const [edit, setEdit] = useState<ScopeEdit | null>(null);

  return (
    <PendingScopeChange
      scope={scope}
      disabled={scope.authority !== session.wallet.vault}
      onPick={setEdit}
      review={
        edit === null ? null : (
          <Review
            action={{ edits: [edit] }}
            landed={
              edit.kind === "cancelChange"
                ? "Canceled the waiting scope change"
                : "Changed the bunker's scope"
            }
            onLanded={props.onLanded}
            onCancel={() => setEdit(null)}
            onDone={() => setEdit(null)}
          />
        )
      }
    />
  );
}

/// The edits of the form, as one text. When another account governs the scope, the form is
/// disabled and names the authority.
function EditScope(props: { scope: ScopeView; onLanded: (landed: Landed) => void }) {
  const { scope } = props;
  const session = useSession();
  const [draft, setDraft] = useState<ScopeDraft>(EMPTY_DRAFT);
  const [action, setAction] = useState<ScopeAction | null>(null);
  const slotTime = useSlotTime();
  const governs = scope.authority === session.wallet.vault;
  const ready = draftEdits(draft, scope, slotTime);
  const delayed = ready.edits.map((edit) => delayedEdit(edit, scope)).find((edit) => edit !== null);
  const immediate = ready.edits.filter((edit) => delayedEdit(edit, scope) === null);
  const warnings = ready.edits.map(editWarning).filter((warning) => warning !== null);
  const change = (next: Partial<ScopeDraft>) => {
    setAction(null);
    setDraft({ ...draft, ...next });
  };
  const toggle = (rule: string) =>
    change({
      remove: draft.remove.includes(rule)
        ? draft.remove.filter((entry) => entry !== rule)
        : [...draft.remove, rule],
    });

  return (
    <Panel size="sm" className="min-w-0">
      <Card.Title>Edit the scope</Card.Title>
      {!governs && (
        <Warning>
          <span className="wrap-anywhere">
            This bunker cannot edit the scope. <Address value={scope.authority} /> governs it.
          </span>
        </Warning>
      )}
      <fieldset disabled={!governs} className="flex min-w-0 flex-col gap-xs border-0 p-0">
        <Field.Root>
          <Field.Label>Add rules</Field.Label>
          <Input
            id="scope-entry"
            value={draft.add}
            placeholder="interface:chewing.glass/token.transfer@^1"
            disabled={!lockPermits(scope.lock, "widen")}
            onChange={(e) => change({ add: e.target.value })}
          />
        </Field.Root>
        {lockPermits(scope.lock, "widen") && <KnownRecipientsField draft={draft} change={change} />}
        {scope.rules.length > 0 && (
          <div className="flex flex-wrap gap-2xs">
            {scope.rules.map(({ rule }) => (
              <Button
                key={rule}
                size="xs"
                variant={draft.remove.includes(rule) ? "primary" : "secondary"}
                aria-pressed={draft.remove.includes(rule)}
                aria-label={`Remove ${rule}`}
                disabled={!lockPermits(scope.lock, "narrow")}
                onClick={() => toggle(rule)}
              >
                Remove {rule}
              </Button>
            ))}
          </div>
        )}
        <Field.Root>
          <Field.Label>Lock</Field.Label>
          <RadioGroup
            value={draft.lock === "keep" ? scope.lock : draft.lock}
            aria-label="Lock"
            onValueChange={(next) => {
              const picked = SCOPE_LOCKS.find((lock) => lock === next);
              change({ lock: picked ?? "keep" });
            }}
          >
            {SCOPE_LOCKS.map((lock) => (
              <Field.Item key={lock}>
                <Radio.Root
                  value={lock}
                  disabled={SCOPE_LOCKS.indexOf(lock) < SCOPE_LOCKS.indexOf(scope.lock)}
                >
                  <Radio.Indicator />
                </Radio.Root>
                <Field.Label>{SCOPE_LOCK_LABEL[lock]}</Field.Label>
              </Field.Item>
            ))}
          </RadioGroup>
        </Field.Root>
        <Field.Root>
          <Field.Label>Maximum message age, in seconds</Field.Label>
          <Input
            id="scope-age"
            value={draft.seconds}
            placeholder={String(scope.maximumAge)}
            disabled={scope.lock === "frozen"}
            onChange={(e) => change({ seconds: e.target.value })}
          />
          {draft.seconds.trim() === "" && (
            <Field.Description>
              Empty keeps {scope.maximumAge} seconds. {AGE_BOUNDS_COPY}
            </Field.Description>
          )}
        </Field.Root>
        <MinimumAgeField
          draft={draft}
          scope={scope}
          slotTime={slotTime}
          disabled={!lockPermits(scope.lock, "setMinimumVersionAge")}
          change={change}
        />
        {scope.guards.length > 0 && (
          <GuardFields
            draft={draft}
            guards={scope.guards}
            disabled={!lockPermits(scope.lock, "removeGuard")}
            change={change}
          />
        )}
        {lockPermits(scope.lock, "follow") && (
          <FollowFields draft={draft} follows={scope.follows} change={change} />
        )}
        <Field.Root>
          <Field.Label>New authority</Field.Label>
          <Input
            id="scope-authority"
            value={draft.authority}
            placeholder="Address that governs the scope"
            onChange={(e) => change({ authority: e.target.value })}
          />
        </Field.Root>
      </fieldset>
      {ready.problem !== null && <Warning>{ready.problem}</Warning>}
      {warnings.map((warning) => (
        <Warning key={warning}>{warning}</Warning>
      ))}
      {delayed !== undefined && (
        <Warning>
          This text only records this change: {describeEdit(delayed)} You finish it on this page
          after {hours(scope.loosenDelayHours)}.
          {immediate.length > 0 && ` This applies now: ${immediate.map(describeEdit).join(" ")}`}
        </Warning>
      )}
      {action === null ? (
        <Button
          className="self-start"
          disabled={!governs || ready.edits.length === 0 || ready.problem !== null}
          onClick={() => setAction({ edits: ready.edits })}
        >
          Review the change
        </Button>
      ) : (
        <Review
          action={action}
          delayed={delayed ?? null}
          landed={
            delayed === undefined
              ? "Changed the bunker's scope"
              : `Recorded a scope change that waits ${hours(scope.loosenDelayHours)}`
          }
          onLanded={props.onLanded}
          onCancel={() => setAction(null)}
          onDone={() => {
            setAction(null);
            setDraft(EMPTY_DRAFT);
          }}
        />
      )}
    </Panel>
  );
}

/// Limits an address input of each added rule to the addresses of the bunker's label book.
function KnownRecipientsField(props: {
  draft: ScopeDraft;
  change: (next: Partial<ScopeDraft>) => void;
}) {
  const { draft, change } = props;

  return (
    <Field.Root>
      <Field.Item>
        <Checkbox.Root
          checked={draft.knownRecipients !== null}
          onCheckedChange={(checked) => change({ knownRecipients: checked ? "to" : null })}
        >
          <Checkbox.Indicator />
        </Checkbox.Root>
        <Field.Label>Known recipients only</Field.Label>
      </Field.Item>
      {draft.knownRecipients !== null && (
        <>
          <Input
            id="known-recipients-input"
            aria-label="Address input"
            value={draft.knownRecipients}
            placeholder="to"
            onChange={(e) => change({ knownRecipients: e.target.value.trim() })}
          />
          <Field.Description>
            Each added rule then allows only the addresses in this bunker's label book as{" "}
            {draft.knownRecipients || "the input"}. The rule reads where {draft.knownRecipients} in
            label book.
          </Field.Description>
        </>
      )}
    </Field.Root>
  );
}

/// The minimum version age in days and hours. A builder update waits the same time in slots, at the
/// cluster's measured slot time.
function MinimumAgeField(props: {
  draft: ScopeDraft;
  scope: ScopeView;
  slotTime: SlotTime | undefined;
  disabled: boolean;
  change: (next: Partial<ScopeDraft>) => void;
}) {
  const { draft, scope, slotTime, change } = props;
  const current = durationText(Number(scope.minimumVersionAgeSeconds));
  const builder =
    slotTime === undefined
      ? null
      : `${scope.minimumBuilderAgeSlots} slots, ${estimatedText(scope.minimumBuilderAgeSlots, slotTime)}`;
  const set = (part: Partial<ScopeDraft["minimumAge"]>) =>
    change({ minimumAge: { ...draft.minimumAge, ...part } });

  return (
    <Field.Root>
      <Field.Label>Minimum version age</Field.Label>
      <div className="flex gap-2xs">
        <Input
          id="minimum-age-days"
          aria-label="Minimum version age, days"
          value={draft.minimumAge.days}
          placeholder="Days"
          disabled={props.disabled || slotTime === undefined}
          onChange={(e) => set({ days: e.target.value })}
        />
        <Input
          id="minimum-age-hours"
          aria-label="Minimum version age, hours"
          value={draft.minimumAge.hours}
          placeholder="Hours"
          disabled={props.disabled || slotTime === undefined}
          onChange={(e) => set({ hours: e.target.value })}
        />
      </div>
      <Field.Description>
        A new version waits this long before the bunker uses it. Empty keeps {current}. A builder
        update waits the same time in slots, at the cluster's current slot time, so its wait is an
        estimate.{" "}
        {builder === null ? "Reading the cluster's slot time…" : `It waits ${builder} now.`} A
        shorter wait lets the bunker do more, so it waits for the delay.
      </Field.Description>
    </Field.Root>
  );
}

/// The guards of the scope, each one with a toggle that removes it. The form adds no guard: a guard
/// that does not know the bunker refuses every text, and also the text that removes it.
function GuardFields(props: {
  draft: ScopeDraft;
  guards: readonly GuardTarget[];
  disabled: boolean;
  change: (next: Partial<ScopeDraft>) => void;
}) {
  const { draft, change } = props;
  const toggle = (program: string) =>
    change({
      removeGuards: draft.removeGuards.includes(program)
        ? draft.removeGuards.filter((entry) => entry !== program)
        : [...draft.removeGuards, program],
    });

  return (
    <Field.Root>
      <Field.Label>Guards</Field.Label>
      <div className="flex flex-wrap gap-2xs">
        {props.guards.map(({ program }) => (
          <Button
            key={program}
            size="xs"
            variant={draft.removeGuards.includes(program) ? "primary" : "secondary"}
            disabled={props.disabled}
            aria-pressed={draft.removeGuards.includes(program)}
            aria-label={`Remove the guard ${program}`}
            onClick={() => toggle(program)}
          >
            Remove the guard {program}
          </Button>
        ))}
      </div>
    </Field.Root>
  );
}

/// The scope that this scope follows. The registry then enforces that scope's settings.
function FollowFields(props: {
  draft: ScopeDraft;
  follows: string | null;
  change: (next: Partial<ScopeDraft>) => void;
}) {
  const { draft, change } = props;

  return (
    <Field.Root>
      <Field.Label>Followed scope</Field.Label>
      <RadioGroup
        value={draft.follow.kind}
        aria-label="Followed scope"
        onValueChange={(next) =>
          change({
            follow:
              next === "stop"
                ? { kind: "stop" }
                : next === "set"
                  ? { kind: "set", scope: "" }
                  : { kind: "keep" },
          })
        }
      >
        <Field.Item>
          <Radio.Root value="keep">
            <Radio.Indicator />
          </Radio.Root>
          <Field.Label>Keep</Field.Label>
        </Field.Item>
        {props.follows !== null && (
          <Field.Item>
            <Radio.Root value="stop">
              <Radio.Indicator />
            </Radio.Root>
            <Field.Label>Stop following</Field.Label>
          </Field.Item>
        )}
        <Field.Item>
          <Radio.Root value="set">
            <Radio.Indicator />
          </Radio.Root>
          <Field.Label>Follow a scope</Field.Label>
        </Field.Item>
      </RadioGroup>
      {draft.follow.kind === "set" && (
        <Input
          id="followed-scope"
          value={draft.follow.scope}
          placeholder="Address of the scope to follow"
          onChange={(e) => change({ follow: { kind: "set", scope: e.target.value } })}
        />
      )}
      {draft.follow.kind === "set" && (
        <Warning>
          The authority of a followed scope that is not frozen can change it. A change can stop
          every action of this bunker, a withdrawal included.
        </Warning>
      )}
    </Field.Root>
  );
}

/// The page creates a scope and a new account, and the account's first text follows the scope.
function NewScopedWallet(props: {
  onLanded: (landed: Landed) => void;
  onOpened: (session: Session) => void;
}) {
  const session = useSession();
  const [rules, setRules] = useState("org:chewing.glass");
  const [cap, setCap] = useState("");
  const guardLamports = cap.trim() === "" ? null : lamportsOf(cap);
  const opening = useMutation({
    mutationFn: () => openScopedWallet(session, rulesOf(rules), guardLamports),
  });
  const opened = opening.data;
  if (session.owner.kind === OWNER_ML_DSA_44)
    return (
      <Panel size="sm" className="min-w-0">
        <Card.Description>
          A bunker with an ML-DSA-44 key cannot create a scoped bunker yet. Open one with a Solana
          wallet instead.
        </Card.Description>
      </Panel>
    );

  if (opened !== undefined) {
    const enter = () => {
      opening.reset();
      props.onOpened(opened.session);
    };

    return (
      <Panel size="sm" className="min-w-0">
        <Card.Title>Join the new scope</Card.Title>
        <Review
          action={{ edits: [{ kind: "follow", follows: opened.follows }] }}
          landed="Joined the new scope"
          session={opened.session}
          onLanded={props.onLanded}
          onCancel={enter}
          onDone={enter}
        />
      </Panel>
    );
  }

  const problem = rulesProblem(rulesOf(rules));

  return (
    <Panel size="sm" className="min-w-0">
      <Card.Description>
        To limit another bunker, create a scoped bunker. Its scope names the intents that it may
        run, and a guard can cap the SOL that it sends.
      </Card.Description>
      <Field.Root>
        <Field.Label>Rules of the scope</Field.Label>
        <Input
          id="scope-rules"
          value={rules}
          placeholder="org:chewing.glass interface:chewing.glass/token.transfer@^1"
          onChange={(e) => setRules(e.target.value)}
        />
        <Field.Description>
          Each rule starts with org:, interface: or impl:. Separate rules with spaces.
        </Field.Description>
      </Field.Root>
      <Field.Root>
        <Field.Label>
          Cap on SOL sent in {GUARD_WINDOW_SECONDS} seconds, in SOL (optional)
        </Field.Label>
        <Input
          id="scope-cap"
          value={cap}
          placeholder="1"
          onChange={(e) => setCap(e.target.value)}
        />
        <Field.Description>
          {cap.trim() === ""
            ? "Empty sets no cap."
            : guardLamports === null
              ? "Enter an amount above zero, with up to nine decimals."
              : "A bunker with a cap can send SOL only. The guard refuses every other token."}
        </Field.Description>
      </Field.Root>
      {problem !== null && <Warning>{problem}</Warning>}
      {guardLamports !== null && <GuardCoverage rules={rulesOf(rules)} />}
      {opening.isError && (
        <TransactionFailure error={opening.error} lead="The scope was not created: " />
      )}
      <Button
        className="self-start"
        loading={opening.isPending}
        disabled={
          rulesOf(rules).length === 0 ||
          problem !== null ||
          (cap.trim() !== "" && guardLamports === null)
        }
        onClick={() => opening.mutate()}
      >
        Create a scoped bunker
      </Button>
    </Panel>
  );
}
