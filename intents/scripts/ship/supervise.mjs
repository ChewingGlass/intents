// Runs one service and owns its log, so that no shell has to stay alive for it:
//
//     node scripts/ship/supervise.mjs <log> -- <command> [arguments]
//
// Each line of output goes to `<log>` with the RPC of `SHIP_REDACT_URL` redacted. This process
// ends when the service ends, and it passes SIGTERM and SIGINT on to the service.

import { spawn } from "node:child_process";
import { createWriteStream } from "node:fs";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { pipeRedacted, redactor } from "../rpc.mjs";

const [log, separator, command, ...args] = process.argv.slice(2);
if (!log || separator !== "--" || !command) {
  console.error("usage: node scripts/ship/supervise.mjs <log> -- <command> [arguments]");
  process.exit(2);
}

const { SHIP_REDACT_URL: url, ...env } = process.env;
const redact = url ? redactor(url) : (text) => text;
const out = createWriteStream(log, { flags: "a", mode: 0o600 });
const child = spawn(command, args, { stdio: ["ignore", "pipe", "pipe"], env });

pipeRedacted(child.stdout, out, redact);
pipeRedacted(child.stderr, out, redact);
for (const signal of ["SIGTERM", "SIGINT"]) process.on(signal, () => child.kill(signal));

child.on("error", (error) => {
  out.write(`supervise: ${redact(error.message)}\n`);
  process.exitCode = 1;
});
child.on("exit", (code, signal) => {
  out.end(`supervise: ${command} stopped with ${signal ?? `code ${code}`}\n`, () =>
    process.exit(code ?? 1)
  );
});
