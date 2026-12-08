// Commands with a log file each, run alone or as a graph of tasks. A task starts once the tasks that
// it names in `after` pass. The first failure stops every running task and starts no new one.

import { spawn } from "node:child_process";
import { createWriteStream, mkdirSync } from "node:fs";
import { join } from "node:path";

const running = new Set();

/// Kills every running command, as on exit.
export function stopAll() {
  for (const child of running) {
    try {
      process.kill(-child.pid, "SIGTERM");
    } catch {
      // The process group ended already.
    }
  }
}

process.once("exit", stopAll);
for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => process.exit(130));

export const seconds = (ms) => {
  const total = Math.round(ms / 100) / 10;
  return total < 60
    ? `${total}s`
    : `${Math.floor(total / 60)}m${String(Math.round(total % 60)).padStart(2, "0")}s`;
};

/// Runs `command` with its output in `log`. `redact` rewrites each chunk before it is written. It
/// resolves to `{ ok, ms, log, output }`; `output` holds the last 64 KiB.
export function runLogged({ command, cwd, env, log, redact = (text) => text, timeoutMs }) {
  mkdirSync(join(log, ".."), { recursive: true });
  const file = createWriteStream(log, { mode: 0o600 });
  const started = Date.now();

  return new Promise((resolve) => {
    const child = spawn(command[0], command.slice(1), {
      cwd,
      env: env ?? process.env,
      stdio: ["ignore", "pipe", "pipe"],
      detached: true,
    });
    running.add(child);

    let output = "";
    const keep = (chunk) => {
      const text = redact(chunk.toString());
      file.write(text);
      output = (output + text).slice(-65_536);
    };
    child.stdout.on("data", keep);
    child.stderr.on("data", keep);

    let timedOut = false;
    const timer = timeoutMs
      ? setTimeout(() => {
          timedOut = true;
          keep(`\nship: stopped after ${seconds(timeoutMs)}\n`);
          process.kill(-child.pid, "SIGTERM");
        }, timeoutMs)
      : undefined;

    const finish = (ok, note = "") => {
      clearTimeout(timer);
      running.delete(child);
      if (note) keep(note);
      file.end(() => resolve({ ok, ms: Date.now() - started, log, output, timedOut }));
    };
    child.on("error", (error) => finish(false, `\nship: ${error.message}\n`));
    child.on("close", (code) => finish(code === 0));
  });
}

/// Runs the tasks of a graph, at most `jobs` at once, and prints one line for each. It resolves to
/// the failed task, or `undefined` when every task passed.
export async function runGraph(tasks, { jobs, logs }) {
  const pending = new Map(tasks.map((task) => [task.name, task]));
  const passed = new Set();
  const active = new Map();
  let failed;

  const ready = () =>
    [...pending.values()].filter((task) => (task.after ?? []).every((name) => passed.has(name)));

  const startReady = () => {
    for (const task of ready()) {
      if (active.size >= jobs || failed) return;

      pending.delete(task.name);
      const log = join(logs, `${task.name.replaceAll(/[^a-z0-9.-]+/gi, "-")}.log`);
      active.set(
        task.name,
        runLogged({ ...task, log }).then((result) => ({ task, result }))
      );
    }
  };

  startReady();
  while (active.size > 0) {
    const { task, result } = await Promise.race(active.values());
    active.delete(task.name);

    const mark = result.ok ? "ok  " : failed ? "stop" : "FAIL";
    console.log(`  ${mark} ${task.name.padEnd(28)} ${seconds(result.ms).padStart(7)}`);

    if (result.ok) {
      passed.add(task.name);
      startReady();
    } else if (!failed) {
      failed = { task, result };
      console.log(`  log: ${result.log}`);
      stopAll();
    }
  }

  if (!failed && pending.size > 0) {
    throw new Error(`these tasks wait on a missing task: ${[...pending.keys()].join(", ")}`);
  }

  return failed;
}
