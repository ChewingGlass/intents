// One lock for `ship.mjs` and `host.mjs`, so two runs never work in one worktree together.
// The lock is a file in `target/` that holds the PID and the commit of its holder.

import { execFileSync } from "node:child_process";
import { closeSync, mkdirSync, openSync, readFileSync, rmSync, writeSync } from "node:fs";
import { join } from "node:path";

/// The commit that `HEAD` names in `repo`.
export function headCommit(repo) {
  return execFileSync("git", ["rev-parse", "HEAD"], { cwd: repo, encoding: "utf8" }).trim();
}

function isAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === "EPERM";
  }
}

function readHolder(path) {
  try {
    const [pid, commit, name] = readFileSync(path, "utf8").trim().split(/\s+/);
    return { pid: Number(pid), commit, name };
  } catch {
    return undefined;
  }
}

/// Takes the lock, or throws with the PID and the commit of the holder. A lock whose process is
/// gone is removed first. The returned `finish` releases the lock and throws when `HEAD` is no
/// longer the commit that the run started on. `release` only releases.
export function acquireLock(repo, name) {
  const dir = join(repo, "target");
  const path = join(dir, "ship.lock");
  const commit = headCommit(repo);
  mkdirSync(dir, { recursive: true });

  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      const fd = openSync(path, "wx");
      writeSync(fd, `${process.pid} ${commit} ${name}\n`);
      closeSync(fd);
      return makeHandle(repo, path, commit);
    } catch (error) {
      if (error.code !== "EEXIST") throw error;

      const holder = readHolder(path);
      if (holder === undefined || !Number.isInteger(holder.pid) || !isAlive(holder.pid)) {
        rmSync(path, { force: true });
        continue;
      }

      throw new Error(
        `${name} refuses to run. ${holder.name ?? "A run"} holds ${path}: PID ${holder.pid}, commit ${holder.commit}.`
      );
    }
  }

  throw new Error(`cannot take ${path}`);
}

function makeHandle(repo, path, commit) {
  const release = () => {
    if (readHolder(path)?.pid === process.pid) rmSync(path, { force: true });
  };
  process.on("exit", release);
  for (const signal of ["SIGINT", "SIGTERM"]) {
    process.on(signal, () => {
      release();
      process.exit(130);
    });
  }

  return {
    commit,
    release,
    finish() {
      const now = headCommit(repo);
      release();
      if (now !== commit)
        throw new Error(`HEAD moved during the run, from ${commit} to ${now}. Treat the run as void.`);
    },
  };
}
