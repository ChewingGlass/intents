// Pushes `main` to `origin` as a fast-forward. It refuses a branch other than `main`, a tree with
// changes to tracked files, and any commit to push whose signature `git` does not verify (`%G?` is
// not `G`). Untracked files do not count, because the builds read only commits.

import { execFileSync, spawnSync } from "node:child_process";
import { join } from "node:path";

import { runLogged } from "./tasks.mjs";

const TIMEOUT_MS = 60_000;
const SSH_HINT =
  "The push timed out. Check that SSH_AUTH_SOCK names a running agent and that `ssh-add -l` lists a key.";

const git = (repo, args) => execFileSync("git", ["-C", repo, ...args], { encoding: "utf8" }).trim();

/// The commits that `origin/main` lacks, each with its signature status, or the reason to refuse.
function pushPlan(repo) {
  const branch = git(repo, ["rev-parse", "--abbrev-ref", "HEAD"]);
  if (branch !== "main") return { refusal: `the branch is ${branch}, not main` };

  const dirty = git(repo, ["status", "--porcelain", "--untracked-files=no"]);
  if (dirty) return { refusal: `the tree has changes to tracked files:\n${dirty}` };

  const ancestor = spawnSync("git", [
    "-C",
    repo,
    "merge-base",
    "--is-ancestor",
    "origin/main",
    "HEAD",
  ]);
  if (ancestor.status !== 0)
    return { refusal: "origin/main is not an ancestor of HEAD, so a push is not a fast-forward" };

  const commits = git(repo, ["log", "--format=%h %G? %s", "origin/main..HEAD"])
    .split("\n")
    .filter(Boolean);
  const unsigned = commits.filter((line) => line.split(" ")[1] !== "G");
  if (unsigned.length > 0)
    return { refusal: `these commits have no good signature:\n${unsigned.join("\n")}` };

  return { commits };
}

export async function push(ship) {
  const fetched = await runLogged({
    command: ["git", "-C", ship.repo, "fetch", "origin", "main"],
    log: join(ship.logs, "push-fetch.log"),
    timeoutMs: TIMEOUT_MS,
  });
  if (!fetched.ok)
    throw new Error(fetched.timedOut ? SSH_HINT : `git fetch failed. See ${fetched.log}`);

  const plan = pushPlan(ship.repo);
  if (plan.refusal && ship.dryRun) {
    console.log(`  would refuse: ${plan.refusal}`);
    return;
  }
  if (plan.refusal) throw new Error(`push refused: ${plan.refusal}`);

  if (plan.commits.length === 0) {
    console.log("  origin/main holds HEAD already");
    return;
  }

  for (const commit of plan.commits) console.log(`  ${commit}`);
  if (ship.dryRun) {
    console.log(`  would push ${plan.commits.length} commits to origin/main`);
    return;
  }

  const pushed = await runLogged({
    command: ["git", "-C", ship.repo, "push", "origin", "HEAD:refs/heads/main"],
    log: join(ship.logs, "push.log"),
    timeoutMs: TIMEOUT_MS,
  });
  if (!pushed.ok)
    throw new Error(pushed.timedOut ? SSH_HINT : `git push failed. See ${pushed.log}`);
}
