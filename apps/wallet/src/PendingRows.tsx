import type { PendingInput } from "@intents/command/fill/pending-inputs";
import { Spinner } from "@solana/ui/spinner";
import { ITEM } from "@solana/ui/surfaces";

/// The inputs that a read has not filled, at the top of the suggestion list where their quoted row
/// will show. No key picks a row, so a person waits for the read or types the value.
export function PendingRows(props: { inputs: readonly PendingInput[] }) {
  if (props.inputs.length === 0) return null;

  return (
    <ul aria-label="Waiting for a read" className="flex flex-col">
      {props.inputs.map((input) => (
        <li key={input.key} aria-busy="true" className={`${ITEM} w-full text-subtle`}>
          <Spinner aria-hidden />
          <span className="min-w-0 flex-1 truncate">{input.label}</span>
          <span className="min-w-0 truncate type-body-xs">{input.note}</span>
        </li>
      ))}
    </ul>
  );
}
