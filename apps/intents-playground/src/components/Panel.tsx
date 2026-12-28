import { Card } from "@solana/ui/card";
import type { ComponentProps } from "react";

/// A card that is not a link. `Card.Root` renders an anchor by default, and an anchor cannot hold
/// the links and buttons that these cards hold.
export function Panel(props: ComponentProps<typeof Card.Root>) {
  return <Card.Root render={<section />} {...props} />;
}
