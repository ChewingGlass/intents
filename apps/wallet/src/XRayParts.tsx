// The parts that each view of the X-ray draws with: a numbered stage, a block of code, and a folded
// service call.

import { RiCheckLine, RiFileCopyLine } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Fragment, type ReactNode, useState } from "react";

export function Stage(props: {
  number: number;
  lead: string;
  calls?: ReactNode;
  children: ReactNode;
}) {
  return (
    <li className="flex min-w-0 flex-col gap-sm rounded-lg bg-elevated p-lg max-sm:p-md">
      <div className="flex items-start gap-sm">
        <span className="flex size-control-2xs shrink-0 items-center justify-center rounded-full bg-brand-subtle type-mono-xs text-brand">
          {props.number}
        </span>
        <h3 className="type-body-md-strong">{props.lead}</h3>
      </div>
      {props.children}
      {props.calls !== undefined && (
        <div className="mt-auto flex flex-col gap-xs">{props.calls}</div>
      )}
    </li>
  );
}

export function Code(props: { children: string; label?: string; copy?: boolean }) {
  return (
    <div className="flex min-w-0 flex-col gap-2xs">
      {(props.label !== undefined || props.copy === true) && (
        <div className="flex items-center justify-between gap-xs">
          <span className="type-body-xs text-subtle">{props.label}</span>
          {props.copy === true && <CopyButton text={props.children} />}
        </div>
      )}
      <pre className="max-h-96 overflow-auto rounded-item bg-sunken p-sm type-mono-xs whitespace-pre-wrap text-strong wrap-anywhere">
        {props.children}
      </pre>
    </div>
  );
}

const COPIED_MS = 1500;

function CopyButton(props: { text: string }) {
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

/// An id or a path, which breaks after a dot or a slash of its name, and before its version.
export function Breakable(props: { text: string }) {
  const [name = "", version] = props.text.split("@");
  const parts = name.split(/(?<=[./])/);

  return (
    <>
      {parts.map((part, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one fixed text.
        <Fragment key={index}>
          {part}
          <wbr />
        </Fragment>
      ))}
      {version !== undefined && <span className="whitespace-nowrap">@{version}</span>}
    </>
  );
}

/// A service call, folded until the person opens it.
export function Call(props: { call: string; request?: unknown; response?: unknown }) {
  return (
    <details className="rounded-item border border-default px-sm py-xs">
      <summary className="cursor-pointer type-mono-xs text-brand">
        <Breakable text={props.call} />
      </summary>
      <div className="flex flex-col gap-xs pt-xs">
        {props.request !== undefined && (
          <Code label="Request">{JSON.stringify(props.request, null, 2)}</Code>
        )}
        {props.response !== undefined && (
          <Code label="Response">{JSON.stringify(props.response, null, 2)}</Code>
        )}
      </div>
    </details>
  );
}
