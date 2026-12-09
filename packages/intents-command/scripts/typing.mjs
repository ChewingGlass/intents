// Runs the typing walks. `--live` records the fixtures again from the devnet service and RPC, and
// `--report <dir>` writes each walk's steps there. See the README, "Typing walks".

import { spawnSync } from "node:child_process";

const args = process.argv.slice(2);
const at = args.indexOf("--report");
const env = {
  ...process.env,
  ...(args.includes("--live") ? { TYPING_LIVE: "1" } : {}),
  ...(at === -1 ? {} : { TYPING_REPORT: args[at + 1] }),
};
const run = spawnSync("vitest", ["run", "src/typing"], { stdio: "inherit", env, shell: false });
process.exit(run.status ?? 1);
