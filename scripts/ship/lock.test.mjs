import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { acquireLock } from "./lock.mjs";

function repoWithCommit() {
  const repo = mkdtempSync(join(tmpdir(), "ship-lock-"));
  const git = (...args) => execFileSync("git", args, { cwd: repo, stdio: "ignore" });
  git("init", "-q");
  git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "a");
  return { repo, git };
}

test("a second run refuses and names the holder", () => {
  const { repo } = repoWithCommit();
  const lock = acquireLock(repo, "ship");
  assert.throws(() => acquireLock(repo, "host"), new RegExp(`PID ${process.pid}, commit ${lock.commit}`));
  lock.release();
  assert.equal(existsSync(join(repo, "target/ship.lock")), false);
  acquireLock(repo, "host").release();
});

test("a lock of a dead process is taken over", () => {
  const { repo } = repoWithCommit();
  const first = acquireLock(repo, "ship");
  writeFileSync(join(repo, "target/ship.lock"), "999999 abc ship\n");
  acquireLock(repo, "host").release();
  first.release();
});

test("finish fails when HEAD moved", () => {
  const { repo, git } = repoWithCommit();
  const lock = acquireLock(repo, "ship");
  git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "b");
  assert.throws(() => lock.finish(), /HEAD moved/);
  assert.equal(existsSync(join(repo, "target/ship.lock")), false);
});
