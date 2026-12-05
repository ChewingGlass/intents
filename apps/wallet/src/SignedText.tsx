import { RiCheckLine } from "@remixicon/react";

import type { Planned } from "@/devnet/intent";

/// The exact text that the owner's wallet shows, and the guarantees that the chain checks, as the
/// service rendered them.
export function SignedText(props: {
  planned: Planned;
  guarantees: string[];
  signed: boolean;
  developer: boolean;
}) {
  return (
    <div className="flex flex-col gap-xs">
      <span className="type-body-xs-strong text-subtle">
        {props.signed ? "You signed" : "You sign"}
      </span>
      <TextBox text={props.planned.text.text} />
      <ul className="flex flex-col gap-xs">
        {props.guarantees.map((guarantee) => (
          <li key={guarantee} className="flex items-start gap-xs type-body-sm text-strong">
            <RiCheckLine className="size-icon-sm shrink-0 text-success" aria-hidden />
            <span className="cap-trim min-w-0 wrap-anywhere">{guarantee}</span>
          </li>
        ))}
      </ul>
      {props.developer && (
        <RegistryEntry
          interface={props.planned.intent.interface}
          implementation={props.planned.intent.implementation ?? ""}
        />
      )}
    </div>
  );
}

/// A text as the owner's wallet shows it, with its line breaks.
export function TextBox(props: { text: string }) {
  return (
    <pre className="signed-text rounded-item bg-emphasized px-md py-sm type-mono-sm text-strong">
      {props.text}
    </pre>
  );
}

function RegistryEntry(entry: { interface: string; implementation: string }) {
  return (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-md gap-y-2xs type-body-xs">
      <dt className="text-subtle">Interface</dt>
      <dd className="type-mono-sm text-strong">{entry.interface}</dd>
      <dt className="text-subtle">Implementation</dt>
      <dd className="type-mono-sm text-strong">{entry.implementation}</dd>
    </dl>
  );
}
