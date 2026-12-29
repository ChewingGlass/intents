// The warning of a change that no later text can undo: inline above the signed text, and as the
// dialog that the owner confirms before the wallet signs. The owner types the bunker's name to
// confirm, so a hurried click cannot sign it.

import { RiAlertFill } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";
import { AlertDialog } from "@solana/ui/alert-dialog";
import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useState, useSyncExternalStore } from "react";

import { type OneWayRequest, shownOneWay, subscribeToOneWay } from "@/devnet/one-way-confirmation";
import type { OneWayConfirmation as OneWayChange } from "@/devnet/scope-lockout";
import type { Handover } from "@/model/scope-outcome";

export const ONE_WAY_TITLE = "This cannot be undone";

const HANDOVER_LEAD: Record<Handover["kind"], string> = {
  authority: "Control of its list moves to this address:",
  follow: "It then follows the list at this address:",
};

function Handovers(props: { handovers: readonly Handover[] }) {
  return props.handovers.map((handover) => (
    <div key={handover.kind} className="flex min-w-0 flex-col gap-3xs">
      <span>{HANDOVER_LEAD[handover.kind]}</span>
      <code className="type-mono-sm wrap-anywhere text-strong">{handover.address}</code>
      <span>The wallet cannot check what the owner of that address will do.</span>
    </div>
  ));
}

/// What the bunker can never do again, who takes over, and what it can still do.
function OneWayDetails(props: { change: OneWayChange }) {
  const { outcome, bunker } = props.change;

  return (
    <div className="flex min-w-0 flex-col gap-xs text-start">
      <span>After you sign, {bunker} can never:</span>
      <ul className="flex list-disc flex-col gap-3xs ps-md">
        {outcome.lost.map((item) => (
          <li key={item} className="wrap-anywhere">
            {item}
          </li>
        ))}
      </ul>
      <Handovers handovers={outcome.handovers} />
      <dl className="flex flex-col gap-3xs">
        {outcome.still.map((line) => (
          <div key={line.label} className="flex flex-wrap gap-x-2xs">
            <dt className="type-body-sm-strong">{line.label}:</dt>
            <dd>{line.answer}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/// The warning above the text that the owner signs.
export function OneWayNotice(props: { change: OneWayChange }) {
  return (
    <Alert.Root tone="danger">
      <RiAlertFill aria-hidden />
      <div className="flex min-w-0 flex-1 flex-col gap-xs">
        <Alert.Title>{ONE_WAY_TITLE}</Alert.Title>
        <Alert.Description render={<div />}>
          <OneWayDetails change={props.change} />
        </Alert.Description>
      </div>
    </Alert.Root>
  );
}

function ConfirmName(props: { request: OneWayRequest }) {
  const [typed, setTyped] = useState("");
  const { bunker } = props.request.change;

  return (
    <>
      <Field.Root className="mt-md text-start">
        <Field.Label>Type {bunker} to confirm</Field.Label>
        <Input
          value={typed}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Field.Root>
      <AlertDialog.Footer>
        <AlertDialog.Close render={<Button variant="secondary" />}>Cancel</AlertDialog.Close>
        <Button
          variant="danger"
          disabled={typed.trim() !== bunker}
          onClick={() => props.request.settle(true)}
        >
          Sign this change
        </Button>
      </AlertDialog.Footer>
    </>
  );
}

/// Shows each one-way change that waits for the owner, before the owner's wallet signs it.
export function OneWayConfirmation() {
  const request = useSyncExternalStore(subscribeToOneWay, shownOneWay);

  return (
    <AlertDialog.Root
      open={request !== null}
      onOpenChange={(open) => {
        if (!open) request?.settle(false);
      }}
    >
      <AlertDialog.Portal>
        <AlertDialog.Backdrop />
        <AlertDialog.Popup align="start">
          <div className="flex max-h-[60dvh] min-w-0 flex-col gap-xs overflow-auto">
            <RiAlertFill aria-hidden className="size-icon-lg text-danger" />
            <AlertDialog.Title>{ONE_WAY_TITLE}</AlertDialog.Title>
            <AlertDialog.Description render={<div />}>
              {request !== null && <OneWayDetails change={request.change} />}
            </AlertDialog.Description>
          </div>
          {request !== null && <ConfirmName key={request.id} request={request} />}
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
