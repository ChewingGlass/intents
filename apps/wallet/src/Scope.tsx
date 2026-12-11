import { RiAlertFill } from "@remixicon/react";
import type { BunkerScope } from "@sdp/intents-client/service";
import { Alert } from "@solana/ui/alert";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { bunkerKey, SCOPE_MODE_LABEL, submitScopeChange, useBunkerScope } from "@/devnet/scope";
import {
  describeScopeWarning,
  editWarnings,
  permitsAdminIntent,
  SCOPE_STANDING_LABEL,
  type ScopeEdit,
  scopeStanding,
  scopeWarnings,
} from "@/devnet/scope-standing";
import { useSession } from "@/devnet/session-context";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

const MODE: Record<BunkerScope["mode"], { detail: string; tone: "info" | "success" }> = {
  open: { detail: "Every intent runs.", tone: "info" },
  scoped: { detail: "Only the intents below run.", tone: "success" },
};

type Stage = (edit: ScopeEdit) => void;

/// The vault's scope by name, with its mode. The owner adds and removes entries and switches the
/// mode where the scope permits the admin intent, each change by one signed text. A change that
/// drops `owner.propose` shows its warning before the owner signs.
export function ScopePage(props: { onLanded: (landed: Landed) => void }) {
  const session = useSession();
  const queryClient = useQueryClient();
  const scope = useBunkerScope(session);
  const [staged, setStaged] = useState<ScopeEdit | null>(null);
  const submitting = useMutation({
    mutationFn: (edit: ScopeEdit) => submitScopeChange(session, edit),
    onSuccess: (signature) => {
      setStaged(null);
      props.onLanded(landedOnDevnet("Changed the vault's scope", signature));
      void queryClient.invalidateQueries({ queryKey: bunkerKey(session.bunker.bunker) });
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
    },
  });
  if (scope === null) {
    return (
      <Page title="Scope" description="Reading it from devnet…">
        {null}
      </Page>
    );
  }

  const mode = MODE[scope.mode];
  const busy = submitting.isPending;
  const canWiden = permitsAdminIntent(scope, "widenScope");
  const canNarrow = permitsAdminIntent(scope, "narrowScope");
  const stage: Stage = (edit) => {
    submitting.reset();
    setStaged(edit);
  };

  return (
    <Page title="Scope" description="The intents that the vault runs.">
      <Card.Root size="sm" className="min-w-0">
        <div className="flex items-center gap-2xs">
          <Card.Description>Mode</Card.Description>
          <Badge tone={mode.tone}>{SCOPE_MODE_LABEL[scope.mode]}</Badge>
          <Badge tone="neutral">{SCOPE_STANDING_LABEL[scopeStanding(scope)]}</Badge>
        </div>
        <Card.Description>{mode.detail}</Card.Description>
        {scopeWarnings(scope).map((warning) => (
          <Warning key={warning.kind}>{describeScopeWarning(warning)}</Warning>
        ))}
        <ScopeEntries scope={scope} busy={busy} canRemove={canNarrow} stage={stage} />
        {canWiden && <AddEntry mode={scope.mode} busy={busy} stage={stage} />}
        <div className="flex flex-wrap gap-2xs">
          {scope.mode === "open" && canNarrow && (
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => stage({ kind: "narrow", remove: [], mode: "scoped" })}
            >
              Make scoped
            </Button>
          )}
          {scope.mode === "scoped" && canWiden && (
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => stage({ kind: "widen", add: [], mode: "open" })}
            >
              Make open
            </Button>
          )}
        </div>
        {staged !== null && (
          <Staged
            scope={scope}
            edit={staged}
            busy={busy}
            onSign={() => submitting.mutate(staged)}
            onCancel={() => setStaged(null)}
          />
        )}
        {submitting.isPending && (
          <p className="type-body-xs text-subtle">Waiting for the scope change to land…</p>
        )}
        {submitting.isError && (
          <TransactionFailure error={submitting.error} lead="The scope change failed: " />
        )}
      </Card.Root>
    </Page>
  );
}

function Warning(props: { children: string }) {
  return (
    <Alert.Root tone="warning">
      <RiAlertFill aria-hidden />
      <Alert.Description>{props.children}</Alert.Description>
    </Alert.Root>
  );
}

function describeEdit(edit: ScopeEdit): string {
  switch (edit.kind) {
    case "widen":
      return edit.add.length === 0
        ? `Make the scope ${edit.mode}.`
        : `Add ${edit.add.join(", ")} and make the scope ${edit.mode}.`;
    case "narrow":
      return edit.remove.length === 0
        ? `Make the scope ${edit.mode}.`
        : `Remove ${edit.remove.join(", ")} and make the scope ${edit.mode}.`;
    default:
      return edit satisfies never;
  }
}

/// The change that waits for the owner's signature, with the warnings that it adds.
function Staged(props: {
  scope: BunkerScope;
  edit: ScopeEdit;
  busy: boolean;
  onSign: () => void;
  onCancel: () => void;
}) {
  return (
    <div className="flex flex-col gap-2xs">
      <Card.Description>{describeEdit(props.edit)}</Card.Description>
      {editWarnings(props.scope, props.edit).map((warning) => (
        <Warning key={warning.kind}>{describeScopeWarning(warning)}</Warning>
      ))}
      <div className="flex gap-2xs">
        <Button size="sm" loading={props.busy} onClick={props.onSign}>
          Sign the change
        </Button>
        <Button size="sm" variant="ghost" disabled={props.busy} onClick={props.onCancel}>
          Cancel
        </Button>
      </div>
    </div>
  );
}

function ScopeEntries(props: {
  scope: BunkerScope;
  busy: boolean;
  canRemove: boolean;
  stage: Stage;
}) {
  const { scope } = props;
  if (scope.entries.length === 0) {
    return (
      <Card.Description>
        {scope.mode === "open" ? "No entries." : "No entries, so the vault runs no intent."}
      </Card.Description>
    );
  }

  return (
    <List.Root aria-label="Scope entries">
      {scope.entries.map((entry) => (
        <List.Item key={entry.name}>
          <span className="min-w-0 flex-1 wrap-anywhere type-body-sm">{entry.name}</span>
          {props.canRemove && (
            <Button
              size="xs"
              variant="ghost"
              aria-label={`Remove ${entry.name}`}
              disabled={props.busy}
              onClick={() =>
                props.stage({ kind: "narrow", remove: [entry.name], mode: scope.mode })
              }
            >
              Remove
            </Button>
          )}
        </List.Item>
      ))}
    </List.Root>
  );
}

/// Names separated by spaces or commas, each added by one text.
function AddEntry(props: { mode: BunkerScope["mode"]; busy: boolean; stage: Stage }) {
  const [name, setName] = useState("");

  return (
    <Field.Root>
      <Field.Label>Add entries</Field.Label>
      <div className="flex gap-2xs">
        <Input
          id="scope-entry"
          className="min-w-0 flex-1"
          value={name}
          placeholder="interface:chewing.glass/token.transfer@^1"
          onChange={(e) => setName(e.target.value)}
        />
        <Button
          variant="secondary"
          disabled={name.trim() === "" || props.busy}
          onClick={() => {
            props.stage({ kind: "widen", add: name.trim().split(/[\s,]+/), mode: props.mode });
            setName("");
          }}
        >
          Add
        </Button>
      </div>
    </Field.Root>
  );
}
