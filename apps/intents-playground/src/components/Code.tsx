import { fromBase64 } from "@intents/client/encoding";
import { Tabs } from "@solana/ui/tabs";
import { useState } from "react";
import { CopyButton } from "@/components/CopyButton";

/// A snippet as it shows, and as it copies when the shown text leaves out a long value.
export interface Snippet {
  shown: string;
  copied: string;
}

export const CODE_BOX =
  "max-h-96 min-w-0 overflow-auto rounded-item bg-sunken p-sm type-mono-xs text-strong";

/// A code block with a copy button. Code surfaces are the only place that the playground uses a
/// monospace font.
export function Code({ text, copy }: { text: string; copy?: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      <div className="flex justify-end">
        <CopyButton text={copy ?? text} />
      </div>
      <pre className={CODE_BOX}>{text}</pre>
    </div>
  );
}

/// Snippets in several languages, one shown at a time.
export function Snippets({ snippets }: { snippets: Record<string, string | Snippet> }) {
  const names = Object.keys(snippets);
  const [chosen, setChosen] = useState(names[0] ?? "");
  const snippet = snippets[chosen] ?? "";
  const shown = typeof snippet === "string" ? snippet : snippet.shown;
  const copied = typeof snippet === "string" ? snippet : snippet.copied;

  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      <div className="flex flex-wrap items-center justify-between gap-xs">
        <Tabs.Root
          value={chosen}
          onValueChange={(value) => setChosen(String(value))}
          variant="pill"
          size="sm"
        >
          <Tabs.List aria-label="Language">
            {names.map((name) => (
              <Tabs.Tab key={name} value={name}>
                {name}
              </Tabs.Tab>
            ))}
            <Tabs.Indicator />
          </Tabs.List>
        </Tabs.Root>
        <CopyButton text={copied} />
      </div>
      <pre className={CODE_BOX}>{shown}</pre>
    </div>
  );
}

/// The bytes as rows of 16, each with its offset.
export function hexDump(base64: string): string {
  const bytes = fromBase64(base64);
  const rows = Array.from({ length: Math.ceil(bytes.length / 16) }, (_, row) => {
    const slice = Array.from(bytes.slice(row * 16, row * 16 + 16));
    const hex = slice.map((byte) => byte.toString(16).padStart(2, "0")).join(" ");

    return `${(row * 16).toString(16).padStart(4, "0")}  ${hex}`;
  });

  return rows.join("\n");
}
