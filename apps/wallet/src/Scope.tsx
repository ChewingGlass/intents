import { RiAlertFill } from "@remixicon/react";
import { type BunkerScope, SCOPE_MODES, type ScopeMode } from "@sdp/intents-client/service";
import { Alert } from "@solana/ui/alert";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { confirmRevocation } from "@/devnet/revocation";
import {
  bunkerKey,
  SCOPE_MODE_LABEL,
  type ScopeChange,
  submitScopeChange,
  useBunkerScope,
} from "@/devnet/scope";
import {
  describeScopeWarning,
  SCOPE_STANDING_LABEL,
  scopeEntriesOf,
  scopeStanding,
  scopeWarnings,
} from "@/devnet/scope-standing";
import { useSession } from "@/devnet/session-context";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";
import { TransactionFailure } from "./TransactionFailure";

const MODE: Record<ScopeMode, { detail: string; tone: "info" | "success" | "warning" }> = {
  open: { detail: "Every intent runs.", tone: "info" },
  scoped: { detail: "Only the intents below run.", tone: "success" },
  narrowOnly: {
    detail: "Only the intents below run, and entries can only be removed.",
    tone: "warning",
  },
  frozen: { detail: "Only the intents below run, and nothing changes them.", tone: "warning" },
};

/// The modes that the scope can move to: each mode after the current one.
function stricterModes(mode: ScopeMode): ScopeMode[] {
  return SCOPE_MODES.slice(SCOPE_MODES.indexOf(mode) + 1);
}

type Change = (edit: Partial<ScopeChange>) => void;

/// The vault's scope by name, with its mode. The owner adds and removes entries and makes the mode
/// stricter here, each change by one signed text.
export function ScopePage(props: { onLanded: (landed: Landed) => void }) {
  const session = useSession();
  const owner = session.owner.address;
  const queryClient = useQueryClient();
  const scope = useBunkerScope(owner);
  const confirming = useMutation({
    mutationFn: confirmRevocation,
    onSuccess: (signature) => {
      props.onLanded(landedOnDevnet("Changed the vault's scope", signature));
      void queryClient.invalidateQueries({ queryKey: bunkerKey(owner) });
      void queryClient.invalidateQueries({ queryKey: ["plan"] });
    },
  });
  const submitting = useMutation({
    mutationFn: (change: ScopeChange) => submitScopeChange(session, change),
    onSuccess: (receipt) => confirming.mutate(receipt),
  });
  if (scope === null) {
    return (
      <Page title="Scope" description="Reading it from devnet…">
        {null}
      </Page>
    );
  }

  const mode = MODE[scope.mode];
  const permitted = scopeEntriesOf(scope);
  const warnings = scopeWarnings(permitted);
  const busy = submitting.isPending || confirming.isPending;
  const error = submitting.error ?? confirming.error;
  const change: Change = (edit) => {
    confirming.reset();
    submitting.mutate({ add: [], remove: [], mode: scope.mode, ...edit });
  };

  return (
    <Page title="Scope" description="The intents that the vault runs.">
      <Card.Root size="sm" className="min-w-0">
        <div className="flex items-center gap-2xs">
          <Card.Description>Mode</Card.Description>
          <Badge tone={mode.tone}>{SCOPE_MODE_LABEL[scope.mode]}</Badge>
          <Badge tone="neutral">{SCOPE_STANDING_LABEL[scopeStanding(permitted)]}</Badge>
        </div>
        <Card.Description>{mode.detail}</Card.Description>
        {warnings.map((warning) => (
          <Alert.Root key={warning.kind} tone="warning">
            <RiAlertFill aria-hidden />
            <Alert.Description>{describeScopeWarning(warning)}</Alert.Description>
          </Alert.Root>
        ))}
        <ScopeEntries scope={scope} busy={busy} change={change} />
        {(scope.mode === "open" || scope.mode === "scoped") && (
          <AddEntry busy={busy} change={change} />
        )}
        <div className="flex flex-wrap gap-2xs">
          {stricterModes(scope.mode).map((next) => (
            <Button
              key={next}
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => change({ mode: next })}
            >
              Make {SCOPE_MODE_LABEL[next].toLowerCase()}
            </Button>
          ))}
        </div>
        {submitting.isPending && (
          <p className="type-body-xs text-subtle">Submitting the scope change…</p>
        )}
        {confirming.isPending && (
          <p className="type-body-xs text-subtle">
            Scope change submitted. Waiting for devnet confirmation…
          </p>
        )}
        {error !== null && (
          <TransactionFailure error={error} lead="The scope change could not be confirmed: " />
        )}
      </Card.Root>
    </Page>
  );
}

function ScopeEntries(props: { scope: BunkerScope; busy: boolean; change: Change }) {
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
          {scope.mode !== "frozen" && (
            <Button
              size="xs"
              variant="ghost"
              aria-label={`Remove ${entry.name}`}
              disabled={props.busy}
              onClick={() => props.change({ remove: [entry.name] })}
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
function AddEntry(props: { busy: boolean; change: Change }) {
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
            props.change({ add: name.trim().split(/[\s,]+/) });
            setName("");
          }}
        >
          Add
        </Button>
      </div>
    </Field.Root>
  );
}
