// Timing for the e2e scripts. With `--profile` or `E2E_PROFILE=1`, each check prints the
// milliseconds since the check before it in the same flow, and the script prints a summary at exit:
// the slowest steps, and the time that each kind of wait took.
//
// A kind's self time leaves out the time of the kinds nested in it, so the self times add up to at
// most the wall time of one flow. Flows that run at once each count their own time.

import { AsyncLocalStorage } from "node:async_hooks";
import { readFileSync } from "node:fs";

export const PROFILING = process.argv.includes("--profile") || process.env.E2E_PROFILE === "1";

const started = performance.now();
const startedAt = Date.now();
const kinds = new Map();
const steps = [];
const frames = new AsyncLocalStorage();
const flows = new AsyncLocalStorage();
const lastCheck = new Map();

/// The comma-separated values of `--<name>=a,b`, or none.
export const flagList = (name) =>
  process.argv
    .filter((argument) => argument.startsWith(`--${name}=`))
    .flatMap((argument) => argument.slice(name.length + 3).split(","))
    .filter(Boolean);

/// The script's arguments without the flags.
export const positional = () => process.argv.slice(2).filter((argument) => !argument.startsWith("--"));

/// Runs `body` and adds its time to `kind`, less the time of the timed calls inside it.
export async function timed(kind, body) {
  const frame = { nested: 0 };
  const parent = frames.getStore();
  const at = performance.now();

  try {
    return await frames.run(frame, body);
  } finally {
    const elapsed = performance.now() - at;
    const entry = kinds.get(kind) ?? { self: 0, total: 0, count: 0 };
    kinds.set(kind, { self: entry.self + elapsed - frame.nested, total: entry.total + elapsed, count: entry.count + 1 });

    if (parent) parent.nested += elapsed;
  }
}

/// The same as `timed`, for a call that blocks the event loop.
export function timedSync(kind, body) {
  const at = performance.now();

  try {
    return body();
  } finally {
    const elapsed = performance.now() - at;
    const entry = kinds.get(kind) ?? { self: 0, total: 0, count: 0 };
    kinds.set(kind, { self: entry.self + elapsed, total: entry.total + elapsed, count: entry.count + 1 });

    const parent = frames.getStore();
    if (parent) parent.nested += elapsed;
  }
}

/// Runs `body` as the flow `name`, whose checks print under that name and time from its start.
export function inFlow(name, body) {
  lastCheck.set(name, performance.now());

  return flows.run(name, body);
}

/// The current flow's name, or `undefined` outside a flow.
export const currentFlow = () => flows.getStore();

/// The milliseconds since the last check of the current flow. It records the step `text`.
export function markCheck(text) {
  const flow = flows.getStore() ?? "";
  const now = performance.now();
  const ms = now - (lastCheck.get(flow) ?? started);
  lastCheck.set(flow, now);
  steps.push({ flow, text, ms });

  return ms;
}

const rounded = (ms) => `${Math.round(ms)} ms`.padStart(10);

/// The upstream calls that the datasource proxy logged while this script ran.
function datasourceCalls() {
  const log = process.env.E2E_DATASOURCE_LOG;

  if (!log) return [];

  try {
    return readFileSync(log, "utf8")
      .split("\n")
      .filter(Boolean)
      .map((line) => JSON.parse(line))
      .filter((entry) => entry.at >= startedAt);
  } catch {
    return [];
  }
}

function summary() {
  const wall = performance.now() - started;
  const lines = [`\nprofile: ${steps.length} checks in ${rounded(wall).trim()}`, "the 10 slowest steps:"];
  const slowest = [...steps].sort((a, b) => b.ms - a.ms).slice(0, 10);

  for (const step of slowest) lines.push(`${rounded(step.ms)}  ${step.flow ? `[${step.flow}] ` : ""}${step.text.slice(0, 110)}`);

  lines.push("time by kind (self, total, calls):");
  const sorted = [...kinds.entries()].sort((a, b) => b[1].self - a[1].self);

  for (const [kind, { self, total, count }] of sorted) lines.push(`${rounded(self)} ${rounded(total)} ${String(count).padStart(5)}  ${kind}`);

  const upstream = datasourceCalls();

  if (upstream.length > 0) {
    const ms = upstream.reduce((sum, entry) => sum + entry.ms, 0);
    const addresses = upstream.reduce((sum, entry) => sum + entry.addresses, 0);
    lines.push(`${rounded(ms)} ${"".padStart(10)} ${String(upstream.length).padStart(5)}  surfnet datasource calls (${addresses} addresses cloned or checked)`);
  }

  console.log(lines.join("\n"));
}

if (PROFILING) process.on("exit", summary);
