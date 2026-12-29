// "Open a bunker with its own limits": the owner's wallet creates a shared scope and a new bunker,
// and the bunker's first message follows that scope. A cap limits the SOL that it sends each minute.
// The scope starts from this bunker's rules.

import { GUARD_WINDOW_SECONDS } from "@intents/client/vector-setup-review";
import { OWNER_ML_DSA_44 } from "@intents/owner-keys/signers/ml-dsa-44";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { Collapsible } from "@solana/ui/collapsible";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import type { Landed } from "@/data";
import { rulesOf, rulesProblem } from "@/devnet/scope-edit";
import { openScopedWallet, type Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { lamportsOf } from "@/model/sol-amount";
import { GuardCoverage, Warning } from "@/ScopeSettings";
import { TransactionFailure } from "@/TransactionFailure";
import { ScopeReview } from "./ScopeReview";
import { useScopePage } from "./scope-page-context";

export function ScopedBunker(props: { onOpened: (session: Session) => void }) {
  const session = useSession();

  return (
    <Collapsible.Root>
      <Collapsible.Trigger>Open a bunker with its own limits</Collapsible.Trigger>
      <Collapsible.Panel>
        <div className="flex flex-col gap-xs pt-xs">
          {session.owner.kind === OWNER_ML_DSA_44 ? (
            <Card.Description>
              A bunker with a post-quantum key cannot open a bunker with its own limits yet. Open
              one with a Solana wallet instead.
            </Card.Description>
          ) : (
            <ScopedBunkerForm onOpened={props.onOpened} />
          )}
        </div>
      </Collapsible.Panel>
    </Collapsible.Root>
  );
}

function capDescription(cap: string, lamports: string | null): string {
  if (cap.trim() === "") return "Leave empty for no cap.";

  return lamports === null
    ? "Enter an amount above zero, with up to nine decimals."
    : "A bunker with a cap can send only SOL. It cannot send any other token.";
}

function ScopedBunkerForm(props: { onOpened: (session: Session) => void }) {
  const session = useSession();
  const page = useScopePage();
  const [rules, setRules] = useState(() => page.governing.rules.map(({ rule }) => rule).join(" "));
  const [cap, setCap] = useState("");
  const guardLamports = cap.trim() === "" ? null : lamportsOf(cap);
  const opening = useMutation({
    mutationFn: () => openScopedWallet(session, rulesOf(rules), guardLamports),
  });
  const opened = opening.data;
  if (opened !== undefined)
    return (
      <JoinNewList
        opened={opened}
        onLanded={page.onLanded}
        reset={() => {
          opening.reset();
          props.onOpened(opened.session);
        }}
      />
    );

  const problem = rulesProblem(rulesOf(rules));

  return (
    <>
      <Card.Description>
        Your wallet creates a new scope and a new bunker that follows it. The new bunker can do only
        what the scope allows.
      </Card.Description>
      <Field.Root>
        <Field.Label>Rules of the new scope</Field.Label>
        <Input id="scope-rules" value={rules} onChange={(event) => setRules(event.target.value)} />
        <Field.Description>
          It starts from this bunker's rules. Each rule starts with org:, interface: or impl:.
          Separate rules with spaces.
        </Field.Description>
      </Field.Root>
      <Field.Root>
        <Field.Label>Most SOL it can send in {GUARD_WINDOW_SECONDS} seconds (optional)</Field.Label>
        <Input
          id="scope-cap"
          value={cap}
          placeholder="1"
          onChange={(event) => setCap(event.target.value)}
        />
        <Field.Description>{capDescription(cap, guardLamports)}</Field.Description>
      </Field.Root>
      {problem !== null && <Warning>{problem}</Warning>}
      {guardLamports !== null && <GuardCoverage rules={rulesOf(rules)} />}
      {opening.isError && (
        <TransactionFailure error={opening.error} lead="The new bunker was not opened: " />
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
        Open the bunker
      </Button>
    </>
  );
}

function JoinNewList(props: {
  opened: { session: Session; follows: string };
  onLanded: (landed: Landed) => void;
  reset: () => void;
}) {
  return (
    <>
      <Card.Title>Join the new scope</Card.Title>
      <ScopeReview
        action={{ edits: [{ kind: "follow", follows: props.opened.follows }] }}
        landed="Joined the new scope"
        session={props.opened.session}
        onLanded={props.onLanded}
        onCancel={props.reset}
        onDone={props.reset}
      />
    </>
  );
}
