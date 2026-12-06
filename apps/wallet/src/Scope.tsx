import { type BunkerScope, SCOPE_MODES, type ScopeMode } from "@sdp/intents-client/service";
import { Badge } from "@solana/ui/badge";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { List } from "@solana/ui/list";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { describeUnknown } from "@/devnet/errors";
import {
  bunkerKey,
  changeScope,
  SCOPE_MODE_LABEL,
  type ScopeChange,
  useBunkerScope,
} from "@/devnet/scope";
import { useSession } from "@/devnet/session-context";
import { type Landed, landedOnDevnet } from "./data";
import { Page } from "./Shell";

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
  const owner = session.owner.account.address;
  const queryClient = useQueryClient();
  const scope = useBunkerScope(owner);
  const changing = useMutation({
    mutationFn: (change: ScopeChange) => changeScope(session, change),
    onSuccess: (signature) => {
      props.onLanded(landedOnDevnet("Changed the vault's scope", signature));
      void queryClient.invalidateQueries({ queryKey: bunkerKey(owner) });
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
  const busy = changing.isPending;
  const change: Change = (edit) =>
    changing.mutate({ add: [], remove: [], mode: scope.mode, ...edit });

  return (
    <Page title="Scope" description="The intents that the vault runs.">
      <Card.Root size="sm" className="min-w-0">
        <div className="flex items-center gap-2xs">
          <Card.Description>Mode</Card.Description>
          <Badge tone={mode.tone}>{SCOPE_MODE_LABEL[scope.mode]}</Badge>
        </div>
        <Card.Description>{mode.detail}</Card.Description>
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
        {busy && <p className="type-body-xs text-subtle">Changing the scope…</p>}
        {changing.isError && (
          <p className="type-body-xs text-danger">
            The scope change failed: {describeUnknown(changing.error)}
          </p>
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
