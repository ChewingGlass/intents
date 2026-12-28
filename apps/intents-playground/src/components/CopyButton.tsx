import { RiCheckLine, RiFileCopyLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { useState } from "react";

const COPIED_MS = 1500;

export function CopyButton(props: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(props.text);
    setCopied(true);
    setTimeout(() => setCopied(false), COPIED_MS);
  };

  return (
    <Button
      variant="ghost"
      size="sm"
      trim="end"
      startIcon={copied ? <RiCheckLine aria-hidden /> : <RiFileCopyLine aria-hidden />}
      onClick={copy}
    >
      {copied ? "Copied" : "Copy"}
    </Button>
  );
}
