import { Address } from "@solana/ui/address";
import type { ReactNode } from "react";

import type { NamedPart, ShownName } from "@/names";

function shownAddress(address: string, name: ShownName): ReactNode {
  switch (name.kind) {
    case "own":
      return name.label;
    case "suggested":
      return (
        <>
          {name.label} (<Address value={address} />)
        </>
      );
    case "unnamed":
      return <Address value={address} />;
  }
}

/// A text with each address that the page shortens drawn as an address with a copy button. An
/// address that the own book labels shows its label alone.
export function NamedText(props: { parts: NamedPart[] }) {
  return props.parts.map((part) => (
    <span key={part.start}>
      {part.kind === "text" ? part.text : shownAddress(part.address, part.name)}
    </span>
  ));
}
