import { useState } from "react";

/// Keys whose value only a machine reads. They start folded, so the fields that a caller acts on
/// stay in view.
const FOLDED = new Set([
  "progress",
  "instructions",
  "simulation",
  "computeBudget",
  "intents",
  "signers",
  "rpcCalls",
  "presigned",
]);

/// A long string with no space, such as a transaction, shows its start, and a click shows the rest.
/// Text, such as a message, shows whole.
const LONG_BLOB = 64;
const SHOWN_START = 40;

const LINE = "ps-[2ch] -indent-[2ch]";
const FOLD = "cursor-pointer text-start hover:underline";
const SIZE = "ms-xs text-muted";

/// A JSON value as a tree, with each object and array folded or open.
export function JsonView({ value }: { value: unknown }) {
  return (
    <div className="max-h-96 min-w-0 overflow-auto rounded-item bg-sunken p-sm type-mono-xs text-subtle wrap-anywhere">
      <Node name={null} value={value} last />
    </div>
  );
}

function Node({ name, value, last }: { name: string | null; value: unknown; last: boolean }) {
  const [open, setOpen] = useState(name === null || !FOLDED.has(name));
  const comma = last ? "" : ",";
  const key = name === null ? null : <span className="text-strong">"{name}": </span>;

  if (value === null || typeof value !== "object") {
    return (
      <div className={LINE}>
        {key}
        <Scalar value={value} />
        {comma}
      </div>
    );
  }

  const isArray = Array.isArray(value);
  const entries: [string | null, unknown][] = isArray
    ? value.map((item) => [null, item])
    : Object.entries(value);
  const [opening, closing] = isArray ? ["[", "]"] : ["{", "}"];

  if (!open || entries.length === 0) {
    return (
      <div className={LINE}>
        {key}
        <button type="button" className={FOLD} onClick={() => setOpen(true)}>
          {entries.length === 0 ? `${opening}${closing}` : `${opening} … ${closing}`}
        </button>
        {entries.length > 0 && <span className={SIZE}>{sizeOf(value, entries.length)}</span>}
        {comma}
      </div>
    );
  }

  return (
    <div>
      <div className={LINE}>
        {key}
        <button type="button" className={FOLD} onClick={() => setOpen(false)}>
          {opening}
        </button>
      </div>
      <div className="ps-md">
        {entries.map(([entryName, entry], index) => (
          <Node
            key={entryName ?? index}
            name={entryName}
            value={entry}
            last={index === entries.length - 1}
          />
        ))}
      </div>
      <div className={LINE}>
        {closing}
        {comma}
      </div>
    </div>
  );
}

function Scalar({ value }: { value: unknown }) {
  const [whole, setWhole] = useState(false);

  if (typeof value !== "string") {
    return <span className="text-info">{JSON.stringify(value)}</span>;
  }

  if (value.length <= LONG_BLOB || /\s/.test(value) || whole) {
    return <span className="text-success">{JSON.stringify(value)}</span>;
  }

  return (
    <button type="button" className={`text-success ${FOLD}`} onClick={() => setWhole(true)}>
      "{value.slice(0, SHOWN_START)}…" <span className={SIZE}>{value.length} chars</span>
    </button>
  );
}

function sizeOf(value: object, count: number): string {
  const bytes = JSON.stringify(value).length;

  return bytes >= 1024
    ? `${(bytes / 1024).toFixed(1)} KB`
    : `${count} ${count === 1 ? "entry" : "entries"}`;
}
