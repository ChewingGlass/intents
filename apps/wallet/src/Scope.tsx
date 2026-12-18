import type { GuardTarget } from "@intents/client/vector-create-review";
import { RiAlertFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { Radio } from "@solana/ui/radio";
import { RadioGroup } from "@solana/ui/radio-group";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { isPreviewExpired } from "@/devnet/errors";
import { unguardedIntentsOf } from "@/devnet/guard-coverage";
import {
  SCOPE_LOCK_LABEL,
  type ScopeLock,
  type ScopeRule,
  type ScopeView,
  scopeKey,
  useScope,
} from "@/devnet/scope";
import {
  draftEdits,
  EMPTY_DRAFT,
  landScopeAction,
  planScopeAction,
  rulesOf,
  type ScopeAction,
  type ScopeDraft,
} from "@/devnet/scope-edit";
import { limitTexts } from "@/devnet/scope-limits";
import { openScopedWallet, type Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { unguardedWarning } from "@/model/guard-coverage";
import { lamportsOf } from "@/model/sol-amount";
import { canSign, changedLines } from "@/model/validity";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TextBox } from "./SignedText";
import { TransactionFailure } from "./TransactionFailure";
import { RefreshButton, RefreshedChanges, useValidity, ValidityNote } from "./Validity";

const LOCKS: readonly ScopeLock[] = ["editable", "narrowOnly", "frozen"];

/// The account's scope: the rules that its intents must match, the lock on changing them, the
/// guards and the scope that it follows. Each action is one text that the owner reviews and signs.
/// The authority of an own scope is the bunker, so the owner edits it. A shared scope belongs to
/// its authority.
export function ScopePage(props: {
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
      <EditScope scope={scope} onLanded={props.onLanded} />
      <MoveScope onLanded={props.onLanded} onOpened={props.onOpened} />
      <NewScopedWallet onOpened={props.onOpened} />
    </Page>
  );
}

/// The limits of each rule, written from its interface. A rule without limits has no text.
function useLimitTexts(rules: readonly ScopeRule[]): Map<string, string[]> {
  const read = useQuery({
    queryKey: ["scope-limits", rules.map(({ rule }) => rule)],
    queryFn: async () =>
      new Map(
        await Promise.all(
          rules.map(async ({ rule, limits }) => [rule, await limitTexts(rule, limits)] as const)
        )
      ),
    retry: false,
  });

  return read.data ?? new Map();
}

function CurrentScope(props: { scope: ScopeView }) {
  const { scope } = props;
  const session = useSession();
  const limits = useLimitTexts(scope.rules);

  return (
    <Card.Root size="sm" className="min-w-0">
      <div className="flex items-center gap-2xs">
        <Card.Description>Scope</Card.Description>
        <Badge tone={session.wallet.scope.kind === "own" ? "success" : "info"}>
          {session.wallet.scope.kind === "own" ? "Own scope" : "Shared scope"}
        </Badge>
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
      </Card.Description>
      {scope.rules.length === 0 ? (
        <Card.Description>No rules, so the bunker runs no intent.</Card.Description>
      ) : (
        <List.Root aria-label="Scope rules">
          {scope.rules.map(({ rule }) => (
            <List.Item key={rule}>
              <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">
                {rule}
                {(limits.get(rule) ?? []).map((limit) => (
                  <span key={limit} className="block text-subtle">
                    {limit}
                  </span>
                ))}
              </span>
            </List.Item>
          ))}
        </List.Root>
      )}
      {scope.follows !== null && (
        <Card.Description className="wrap-anywhere">
          Follows <Address value={scope.follows} />. The registry enforces the rules, limits and
          guards of that scope instead of these.
        </Card.Description>
      )}
      {scope.guards.length > 0 && (
        <List.Root aria-label="Scope guards">
          {scope.guards.map((guard) => (
            <List.Item key={guard.program}>
              <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">
                Guard <Address value={guard.program} /> with its config{" "}
                <Address value={guard.config} />.
              </span>
            </List.Item>
          ))}
        </List.Root>
      )}
      {scope.guards.length > 0 && <GuardCoverage rules={scope.rules.map(({ rule }) => rule)} />}
    </Card.Root>
  );
}

/// Warns that the guard does not limit the intents of `rules` that write accounts it cannot measure.
function GuardCoverage(props: { rules: readonly string[] }) {
  const read = useQuery({
    queryKey: ["guard-coverage", props.rules],
    queryFn: () => unguardedIntentsOf(props.rules),
    retry: false,
  });
  const warning = read.data === undefined ? null : unguardedWarning(read.data);

  return warning === null ? null : <Warning>{warning}</Warning>;
}

function Warning(props: { children: ReactNode }) {
  return (
    <Alert.Root tone="warning">
      <RiAlertFill aria-hidden />
      <Alert.Description>{props.children}</Alert.Description>
    </Alert.Root>
  );
}

/// The text of `action`, planned by the service and checked by the page, and the button that signs
/// it. The owner signs only the text shown here.
function Review(props: {
  action: ScopeAction;
  landed: string;
  onDone: (session: Session) => void;
  onCancel: () => void;
  onLanded: (landed: Landed) => void;
}) {
  const session = useSession();
  const queryClient = useQueryClient();
  const planned = useQuery({
    queryKey: ["scope-review", session.wallet.address, JSON.stringify(props.action)],
    queryFn: () => planScopeAction(session, props.action),
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });
  const [refreshedFrom, setRefreshedFrom] = useState<{ text: string; expiresAt: number } | null>(
    null
  );
  const signing = useMutation({
    mutationFn: async () => {
      if (planned.data === undefined) throw new Error("The text is not ready.");

      return landScopeAction(session, props.action, planned.data);
    },
    onSuccess: ({ signature, session: after }) => {
      props.onLanded(landedOnDevnet(props.landed, signature));
      void queryClient.invalidateQueries({ queryKey: scopeKey(session.wallet.scope.address) });
      void queryClient.invalidateQueries({ queryKey: scopeKey(after.wallet.scope.address) });
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
      props.onDone(after);
    },
  });

  const lapsed = signing.isError && isPreviewExpired(signing.error);
  const validity = useValidity(planned.data?.serviceChosen.expiresAt ?? null, {
    refreshing: refreshedFrom !== null && planned.isFetching,
    lateSignature: lapsed,
  });
  const refresh = () => {
    if (planned.data === undefined) return;

    setRefreshedFrom({
      text: planned.data.text.text,
      expiresAt: planned.data.serviceChosen.expiresAt,
    });
    signing.reset();
    void planned.refetch();
  };

  if (planned.isPending) return <p className="type-body-xs text-subtle">Preparing the text…</p>;
  if (planned.isError)
    return (
      <>
        <TransactionFailure error={planned.error} lead="The change cannot run: " />
        <Button className="self-start" variant="ghost" size="sm" onClick={props.onCancel}>
          Close
        </Button>
      </>
    );

  const { text, preview } = planned.data;

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <Card.Description>You sign this text.</Card.Description>
      <TextBox text={text.text} />
      <RefreshedChanges
        changes={
          refreshedFrom !== null && planned.data.serviceChosen.expiresAt !== refreshedFrom.expiresAt
            ? changedLines(refreshedFrom.text, text.text)
            : null
        }
      />
      {preview.alsoRuns.length > 0 && (
        <Card.Description>
          The transaction also runs, without your signature: {preview.alsoRuns.join(" ")}
        </Card.Description>
      )}
      {signing.isError && !lapsed && (
        <TransactionFailure error={signing.error} lead="The scope change failed: " />
      )}
      {validity !== null && <ValidityNote validity={validity} />}
      <div className="flex gap-2xs">
        {validity?.kind === "expired" ? (
          <RefreshButton onRefresh={refresh} />
        ) : (
          <Button
            size="sm"
            loading={signing.isPending}
            disabled={validity === null || !canSign(validity)}
            onClick={() => signing.mutate()}
          >
            Sign
          </Button>
        )}
        <Button size="sm" variant="ghost" disabled={signing.isPending} onClick={props.onCancel}>
          Cancel
        </Button>
      </div>
    </div>
  );
}

/// The edits of the form, as one text. Another account governs a shared scope, so the form is
/// disabled and names the authority.
function EditScope(props: { scope: ScopeView; onLanded: (landed: Landed) => void }) {
  const { scope } = props;
  const session = useSession();
  const [draft, setDraft] = useState<ScopeDraft>(EMPTY_DRAFT);
  const [action, setAction] = useState<ScopeAction | null>(null);
  const governs = scope.authority === session.wallet.vault;
  const ready = draftEdits(draft, scope);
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
    <Card.Root size="sm" className="min-w-0">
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
            onChange={(e) => change({ add: e.target.value })}
          />
        </Field.Root>
        {scope.rules.length > 0 && (
          <div className="flex flex-wrap gap-2xs">
            {scope.rules.map(({ rule }) => (
              <Button
                key={rule}
                size="xs"
                variant={draft.remove.includes(rule) ? "primary" : "secondary"}
                aria-pressed={draft.remove.includes(rule)}
                aria-label={`Remove ${rule}`}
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
            value={draft.lock}
            aria-label="Lock"
            onValueChange={(next) => {
              const picked = LOCKS.find((lock) => lock === next);
              change({ lock: picked ?? "keep" });
            }}
          >
            {LOCKS.map((lock) => (
              <Field.Item key={lock}>
                <Radio.Root value={lock}>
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
            onChange={(e) => change({ seconds: e.target.value })}
          />
          {draft.seconds.trim() === "" && (
            <Field.Description>Empty keeps {scope.maximumAge} seconds.</Field.Description>
          )}
        </Field.Root>
        <GuardFields draft={draft} guards={scope.guards} change={change} />
        <FollowFields draft={draft} follows={scope.follows} change={change} />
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
      {action === null ? (
        <Button
          className="self-start"
          disabled={!governs || ready.edits.length === 0 || ready.problem !== null}
          onClick={() => setAction({ kind: "edit", edits: ready.edits })}
        >
          Review the change
        </Button>
      ) : (
        <Review
          action={action}
          landed="Changed the bunker's scope"
          onLanded={props.onLanded}
          onCancel={() => setAction(null)}
          onDone={() => {
            setAction(null);
            setDraft(EMPTY_DRAFT);
          }}
        />
      )}
    </Card.Root>
  );
}

/// The guards of the scope, each one with a toggle that removes it, and the addresses of a guard
/// to add.
function GuardFields(props: {
  draft: ScopeDraft;
  guards: readonly GuardTarget[];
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
      {props.guards.length > 0 && (
        <div className="flex flex-wrap gap-2xs">
          {props.guards.map(({ program }) => (
            <Button
              key={program}
              size="xs"
              variant={draft.removeGuards.includes(program) ? "primary" : "secondary"}
              aria-pressed={draft.removeGuards.includes(program)}
              aria-label={`Remove the guard ${program}`}
              onClick={() => toggle(program)}
            >
              Remove the guard {program}
            </Button>
          ))}
        </div>
      )}
      <Input
        id="guard-program"
        value={draft.guardProgram}
        placeholder="Program of a guard to add"
        onChange={(e) => change({ guardProgram: e.target.value })}
      />
      <Input
        id="guard-config"
        value={draft.guardConfig}
        placeholder="Config of the guard to add"
        onChange={(e) => change({ guardConfig: e.target.value })}
      />
      <Field.Description>Empty adds no guard. A scope holds at most four guards.</Field.Description>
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
        value={draft.follows}
        aria-label="Followed scope"
        onValueChange={(next) =>
          change({ follows: next === "stop" || next === "set" ? next : "keep" })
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
      {draft.follows === "set" && (
        <Input
          id="followed-scope"
          value={draft.followedScope}
          placeholder="Address of the scope to follow"
          onChange={(e) => change({ followedScope: e.target.value })}
        />
      )}
    </Field.Root>
  );
}

/// A move runs a `Migrate` to the same key. A bunker in a shared scope can return to its own scope,
/// which the text creates when it does not exist. Any bunker can join a shared scope that allows
/// the Vector Migrate intent.
function MoveScope(props: {
  onLanded: (landed: Landed) => void;
  onOpened: (session: Session) => void;
}) {
  const session = useSession();
  const [address, setAddress] = useState("");
  const [action, setAction] = useState<ScopeAction | null>(null);
  const shared = session.wallet.scope.kind === "shared";

  return (
    <Card.Root size="sm" className="min-w-0">
      <Card.Title>Move the bunker</Card.Title>
      {action === null ? (
        <>
          {shared && (
            <Button
              className="self-start"
              variant="secondary"
              onClick={() => setAction({ kind: "useOwn" })}
            >
              Use the own scope
            </Button>
          )}
          <Field.Root>
            <Field.Label>Shared scope address</Field.Label>
            <Input
              id="shared-scope"
              value={address}
              placeholder="Scope address"
              onChange={(e) => setAddress(e.target.value)}
            />
            <Field.Description>
              The shared scope must allow the Vector Migrate intent.
            </Field.Description>
          </Field.Root>
          <Button
            className="self-start"
            disabled={address.trim() === ""}
            onClick={() => setAction({ kind: "join", scope: address.trim() })}
          >
            Join a shared scope
          </Button>
        </>
      ) : (
        <Review
          action={action}
          landed={
            action.kind === "useOwn"
              ? "Moved the bunker to its own scope"
              : "Moved the bunker to a shared scope"
          }
          onLanded={props.onLanded}
          onCancel={() => setAction(null)}
          onDone={(after) => {
            setAction(null);
            props.onOpened(after);
          }}
        />
      )}
    </Card.Root>
  );
}

/// A scope is chosen when an account is created, so the page creates a scope and a new account under
/// it.
function NewScopedWallet(props: { onOpened: (session: Session) => void }) {
  const session = useSession();
  const [rules, setRules] = useState("org:chewing.glass");
  const [cap, setCap] = useState("");
  const guardLamports = cap.trim() === "" ? null : lamportsOf(cap);
  const opening = useMutation({
    mutationFn: () => openScopedWallet(session, rulesOf(rules), guardLamports),
    onSuccess: props.onOpened,
  });

  return (
    <Card.Root size="sm" className="min-w-0">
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
        <Field.Label>Cap on SOL sent, in SOL (optional)</Field.Label>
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
              : ""}
        </Field.Description>
      </Field.Root>
      {guardLamports !== null && <GuardCoverage rules={rulesOf(rules)} />}
      {opening.isError && (
        <TransactionFailure error={opening.error} lead="The scope was not created: " />
      )}
      <Button
        className="self-start"
        loading={opening.isPending}
        disabled={rulesOf(rules).length === 0 || (cap.trim() !== "" && guardLamports === null)}
        onClick={() => opening.mutate()}
      >
        Create a scoped bunker
      </Button>
    </Card.Root>
  );
}
