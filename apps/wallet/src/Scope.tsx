import { RiAlertFill } from "@remixicon/react";
import { Address } from "@solana/ui/address";
import { Alert } from "@solana/ui/alert";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import {
  describeEdit,
  joinSharedScope,
  lockPermits,
  SCOPE_LOCK_LABEL,
  type ScopeEdit,
  type ScopeView,
  scopeKey,
  submitScopeChange,
  useScope,
} from "@/devnet/scope";
import { openScopedWallet, type Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

const LAMPORTS_PER_SOL = 1_000_000_000n;

/// The lamports of a decimal amount of SOL with up to nine decimals, or `null` for other text.
export function lamportsOf(sol: string): string | null {
  const match = /^(\d+)(?:\.(\d{1,9}))?$/.exec(sol.trim());
  if (match === null) return null;

  const total =
    BigInt(match[1] ?? "0") * LAMPORTS_PER_SOL + BigInt((match[2] ?? "").padEnd(9, "0"));

  return total === 0n ? null : total.toString();
}

/// Rules separated by spaces or commas, such as `org:chewing.glass`.
export function rulesOf(text: string): string[] {
  return text.split(/[\s,]+/).filter((rule) => rule !== "");
}

/// The account's scope: the rules that its intents must match, the lock on changing them, and the
/// guard. An own scope is edited with the scope intents that the owner signs. A bunker can join a
/// shared scope that someone else governs, or open a bunker under a new shared scope.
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
      <ScopedWallet scope={scope} onLanded={props.onLanded} />
      <JoinSharedScope onOpened={props.onOpened} onLanded={props.onLanded} />
      <NewScopedWallet onOpened={props.onOpened} />
    </Page>
  );
}

/// A bunker joins a shared scope with a `Migrate` to the same key. The shared scope then limits the
/// bunker, and the bunker stops editing its own entries.
function JoinSharedScope(props: {
  onOpened: (session: Session) => void;
  onLanded: (landed: Landed) => void;
}) {
  const session = useSession();
  const [address, setAddress] = useState("");
  const joining = useMutation({
    mutationFn: () => joinSharedScope(session, address.trim()),
    onSuccess: ({ signature, session: joined }) => {
      props.onOpened(joined);
      props.onLanded(landedOnDevnet("Moved the bunker to a shared scope", signature));
    },
  });

  return (
    <Card.Root size="sm" className="min-w-0">
      <Card.Description>
        Join a shared scope that someone else governs. The shared scope must allow the Vector
        Migrate intent.
      </Card.Description>
      <Field.Root>
        <Field.Label>Shared scope address</Field.Label>
        <Input
          id="shared-scope"
          value={address}
          placeholder="Scope address"
          onChange={(e) => setAddress(e.target.value)}
        />
      </Field.Root>
      {joining.isError && (
        <TransactionFailure error={joining.error} lead="The bunker did not join: " />
      )}
      <Button
        className="self-start"
        loading={joining.isPending}
        disabled={address.trim() === ""}
        onClick={() => joining.mutate()}
      >
        Join a shared scope
      </Button>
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
      </Field.Root>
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

function ScopedWallet(props: { scope: ScopeView; onLanded: (landed: Landed) => void }) {
  const { scope } = props;
  const session = useSession();
  const queryClient = useQueryClient();
  const [staged, setStaged] = useState<ScopeEdit | null>(null);
  const submitting = useMutation({
    mutationFn: (edit: ScopeEdit) => submitScopeChange(session, edit),
    onSuccess: (signature) => {
      setStaged(null);
      props.onLanded(landedOnDevnet("Changed the bunker's scope", signature));
      void queryClient.invalidateQueries({ queryKey: scopeKey(scope.address) });
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
    },
  });
  const busy = submitting.isPending;
  const stage = (edit: ScopeEdit) => {
    submitting.reset();
    setStaged(edit);
  };
  const owns = scope.authority === session.wallet.vault;
  const canWiden = owns && lockPermits(scope.lock, { kind: "widen", add: [] });
  const canNarrow = owns && lockPermits(scope.lock, { kind: "narrow", remove: [] });

  return (
    <Card.Root size="sm" className="min-w-0">
      <div className="flex items-center gap-2xs">
        <Card.Description>Scope</Card.Description>
        <Badge tone={session.wallet.scope.kind === "own" ? "success" : "info"}>
          {session.wallet.scope.kind === "own" ? "Own scope" : "Shared scope"}
        </Badge>
        <Badge tone="neutral">{SCOPE_LOCK_LABEL[scope.lock]}</Badge>
        {scope.guard !== null && <Badge tone="info">Guarded</Badge>}
      </div>
      <Card.Description>
        Only the intents below run. A signed text stays valid for {scope.maximumAge} seconds at
        most.
      </Card.Description>
      {session.wallet.scope.kind === "shared" && (
        <Card.Description className="wrap-anywhere">
          Shared scope <Address value={scope.address} />
        </Card.Description>
      )}
      {!owns && (
        <Warning>
          Another account holds this scope, so this bunker cannot change it. Its authority is{" "}
          {scope.authority}.
        </Warning>
      )}
      <Rules scope={scope} busy={busy} canRemove={canNarrow} stage={stage} />
      {canWiden && <AddRule busy={busy} stage={stage} />}
      {staged !== null && (
        <div className="flex flex-col gap-2xs">
          <Card.Description>{describeEdit(staged)}</Card.Description>
          <div className="flex gap-2xs">
            <Button size="sm" loading={busy} onClick={() => submitting.mutate(staged)}>
              Sign the change
            </Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => setStaged(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}
      {submitting.isPending && (
        <p className="type-body-xs text-subtle">Waiting for the scope change to land…</p>
      )}
      {submitting.isError && (
        <TransactionFailure error={submitting.error} lead="The scope change failed: " />
      )}
      {scope.guard !== null && (
        <Card.Description className="wrap-anywhere">
          Guard <Address value={scope.guard.program} /> with its config{" "}
          <Address value={scope.guard.config} />.
        </Card.Description>
      )}
    </Card.Root>
  );
}

function Warning(props: { children: React.ReactNode }) {
  return (
    <Alert.Root tone="warning">
      <RiAlertFill aria-hidden />
      <Alert.Description>{props.children}</Alert.Description>
    </Alert.Root>
  );
}

function Rules(props: {
  scope: ScopeView;
  busy: boolean;
  canRemove: boolean;
  stage: (edit: ScopeEdit) => void;
}) {
  if (props.scope.rules.length === 0)
    return <Card.Description>No rules, so the bunker runs no intent.</Card.Description>;

  return (
    <List.Root aria-label="Scope rules">
      {props.scope.rules.map(({ rule, limits }) => (
        <List.Item key={rule}>
          <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">
            {rule}
            {limits > 0 && <span className="text-subtle"> · {limits} limits</span>}
          </span>
          {props.canRemove && (
            <Button
              size="xs"
              variant="ghost"
              aria-label={`Remove ${rule}`}
              disabled={props.busy}
              onClick={() => props.stage({ kind: "narrow", remove: [rule] })}
            >
              Remove
            </Button>
          )}
        </List.Item>
      ))}
    </List.Root>
  );
}

function AddRule(props: { busy: boolean; stage: (edit: ScopeEdit) => void }) {
  const [text, setText] = useState("");

  return (
    <Field.Root>
      <Field.Label>Add rules</Field.Label>
      <div className="flex gap-2xs">
        <Input
          id="scope-entry"
          className="min-w-0 flex-1"
          value={text}
          placeholder="interface:chewing.glass/token.transfer@^1"
          onChange={(e) => setText(e.target.value)}
        />
        <Button
          variant="secondary"
          disabled={rulesOf(text).length === 0 || props.busy}
          onClick={() => {
            props.stage({ kind: "widen", add: rulesOf(text) });
            setText("");
          }}
        >
          Add
        </Button>
      </div>
    </Field.Root>
  );
}
