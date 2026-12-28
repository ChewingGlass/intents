import { Address } from "@solana/ui/address";
import type { ReactNode } from "react";

import type { NamedPart, ShownName } from "@/names";

function shownAddress(address: string, name: ShownName, copy: boolean): ReactNode {
  switch (name.kind) {
    case "native":
    case "book":
      return name.label;
    case "suggested":
      return (
        <>
          {name.label} (<Address value={address} copy={copy} />)
        </>
      );
    case "unnamed":
      return <Address value={address} copy={copy} />;
  }
}

/// Each address has a copy button, unless `copy` is false, as in a list of many rows.
export function NamedText(props: { parts: NamedPart[]; copy?: boolean }) {
  return props.parts.map((part) => (
    <span key={part.start}>
      {part.kind === "text" ? part.text : shownAddress(part.address, part.name, props.copy ?? true)}
    </span>
  ));
}
