// The one door to the devnet RPC for `ship.mjs`. The keyed URL lives only in this process and in the
// environment of the long-running services. A child that takes an RPC on its command line or in a
// config gets a proxy on 127.0.0.1, which adds the key. The proxy closes when this process exits.
//
// Ship deploys only through the private RPC of Doppler's project `intents`, config `dev_personal`.
// It never falls back to public devnet.

import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { connect } from "node:tls";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { CLUSTERS, redactor, resolveRpc } from "../rpc.mjs";

const WRAPPED = "INTENTS_DOPPLER_WRAPPED";
const DOPPLER_PROJECT = "intents";

/// Runs this process again under `doppler run`, unless it runs there already. It exits with the
/// child's status.
export function runUnderDoppler() {
  if (process.env[WRAPPED] === "1") {
    if (!process.env.RPC_URL || !process.env.RPC_KEY) {
      throw new Error(
        "Doppler gave no RPC_URL and RPC_KEY. Ship deploys only through the private devnet RPC."
      );
    }
    return;
  }

  const config = process.env.DOPPLER_CONFIG || CLUSTERS.devnet.dopplerConfig;
  const scope = process.env.DOPPLER_SCOPE ? ["--scope", process.env.DOPPLER_SCOPE] : [];
  const args = ["run", ...scope, "--project", DOPPLER_PROJECT, "--config", config, "--"];
  const result = spawnSync("doppler", [...args, process.execPath, ...process.argv.slice(1)], {
    stdio: "inherit",
    env: { ...process.env, [WRAPPED]: "1" },
  });

  if (result.error?.code === "ENOENT") {
    throw new Error(
      "Ship needs the doppler CLI and a login with access to the project intents. It never uses public devnet."
    );
  }
  if (result.error) throw new Error(`doppler did not run: ${result.error.message}`);

  process.exit(result.status ?? 1);
}

/// Forwards each request to `url` and each WebSocket upgrade to its host on port 443.
function startProxy(url, redact) {
  const upstream = new URL(url);
  const path = `${upstream.pathname}${upstream.search}`;

  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);

    try {
      const reply = await fetch(url, {
        method: request.method,
        headers: { "content-type": request.headers["content-type"] ?? "application/json" },
        body: request.method === "POST" ? Buffer.concat(chunks) : undefined,
      });
      response.writeHead(reply.status, {
        "content-type": reply.headers.get("content-type") ?? "application/json",
      });
      response.end(Buffer.from(await reply.arrayBuffer()));
    } catch (error) {
      response.writeHead(502);
      response.end(redact(String(error.message)));
    }
  });

  server.on("upgrade", (request, socket, head) => {
    const host = upstream.hostname;
    const tls = connect({ host, port: 443, servername: host }, () => {
      const headers = Object.entries(request.headers)
        .filter(([name]) => name !== "host")
        .map(([name, value]) => `${name}: ${value}`);
      tls.write(`${[`GET ${path} HTTP/1.1`, `Host: ${host}`, ...headers].join("\r\n")}\r\n\r\n`);
      if (head.length) tls.write(head);
      tls.pipe(socket);
      socket.pipe(tls);
    });

    const close = () => {
      tls.destroy();
      socket.destroy();
    };
    tls.on("error", close);
    socket.on("error", close);
  });

  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      server.unref();
      resolve(`http://127.0.0.1:${server.address().port}`);
    });
  });
}

/// The keyed devnet RPC, checked against devnet's genesis hash, and its proxy.
export async function openRpcDoor() {
  const url = await resolveRpc("devnet");
  const redact = redactor(url);
  const proxy = await startProxy(url, redact);

  /// One JSON-RPC call, in this process.
  const call = async (method, params) => {
    const response = await fetch(url, {
      method: "POST",
      signal: AbortSignal.timeout(30_000),
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
    });
    const body = await response.json();
    if (body.error) throw new Error(`${method}: ${redact(JSON.stringify(body.error))}`);

    return body.result;
  };

  /// The environment of a child that reaches the RPC through the proxy. It holds no key.
  const proxyEnv = (extra = {}) => {
    const { RPC_KEY: _key, ...rest } = process.env;
    return { ...rest, RPC_URL: proxy, INTENTS_RPC: proxy, ...extra };
  };

  /// The environment of a service that outlives this process, so it cannot use the proxy.
  const keyedEnv = (extra = {}) => {
    const { RPC_KEY: _key, ...rest } = process.env;
    return { ...rest, RPC_URL: url, INTENTS_RPC: url, ...extra };
  };

  return { url, proxy, redact, call, proxyEnv, keyedEnv };
}

/// Runs the `solana` CLI against the proxy. Its config names only the proxy, so the key is neither
/// on its command line nor on disk. It resolves to the output, and rejects with it on a failure.
export function solana(door, keypair, args) {
  const folder = mkdtempSync(join(tmpdir(), "ship-solana-"));
  const config = join(folder, "config.yml");
  const fields = [
    `json_rpc_url: "${door.proxy}"`,
    `websocket_url: "${door.proxy.replace("http:", "ws:")}"`,
    `keypair_path: "${keypair}"`,
    "commitment: confirmed",
    "address_labels: {}",
  ];
  writeFileSync(config, `${fields.join("\n")}\n`, { mode: 0o600 });

  return new Promise((resolve, reject) => {
    const child = spawn("solana", ["--config", config, ...args], {
      stdio: ["ignore", "pipe", "pipe"],
      env: door.proxyEnv(),
    });
    let output = "";
    const keep = (chunk) => {
      output += chunk;
    };
    child.stdout.on("data", keep);
    child.stderr.on("data", keep);
    child.on("error", reject);
    child.on("close", (code) => {
      rmSync(folder, { recursive: true, force: true });
      if (code === 0) resolve(door.redact(output));
      else reject(new Error(`solana ${args.slice(0, 2).join(" ")}: ${door.redact(output)}`));
    });
  });
}
