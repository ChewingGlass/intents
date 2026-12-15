// The calls of the Try it tab as curl, TypeScript, Rust, and the CLI.

import type { Snippet } from "@/components/Code";

const SERVICE = import.meta.env.VITE_PLAYGROUND_SERVICE;
const RPC = import.meta.env.VITE_PLAYGROUND_RPC;
const WALLET = "http://127.0.0.1:8794";
const LOCAL_RPC = ["localhost", "127.0.0.1", "[::1]"].includes(new URL(RPC).hostname);
const REVIEW_RPC =
  import.meta.env.VITE_PLAYGROUND_REVIEW_RPC ??
  (LOCAL_RPC ? undefined : "https://independent-rpc.example");
const REVIEW_RPC_FLAG = REVIEW_RPC === undefined ? "" : ' --signing-rpc "$SIGNING_RPC_URL"';

// A single quote ends the shell's quoted string, so each one closes, escapes, and reopens it.
function shellJson(value: object): string {
  return `'${JSON.stringify(value, null, 2).replace(/'/g, "'\\''")}'`;
}

function postCurl(url: string, body: object): string {
  return `curl -s ${url} \\\n  -H 'content-type: application/json' \\\n  -d ${shellJson(body)}`;
}

/// `const <name> = await fetch(...)` of a JSON POST to the service, then `comment`.
function postFetch(name: string, path: string, body: object, comment: string): string {
  const json = JSON.stringify(body, null, 2).replace(/\n/g, "\n  ");

  return `const ${name} = await fetch("${SERVICE}${path}", {\n  method: "POST",\n  headers: { "content-type": "application/json" },\n  body: JSON.stringify(${json}),\n}).then((response) => response.json());\n${comment}`;
}

/// The wallet's `POST /send` of a compiled message, shown with the message cut short.
function sendCurl(compiled: string): Snippet {
  const curl = (message: string) => postCurl(`${WALLET}/send`, { message });

  return { shown: curl(`${compiled.slice(0, 32)}…`), copied: curl(compiled) };
}

export function startSnippets(request: object): Record<string, string> {
  const body = JSON.stringify(request, null, 2);

  return {
    curl: startCurl(request),
    TypeScript: postFetch(
      "answer",
      "/v1/intents",
      request,
      "// Keep answer.progress, and do what answer.next says."
    ),
    Rust: `let request = serde_json::json!(${body});\nlet answer: serde_json::Value = reqwest::blocking::Client::new()\n    .post("${SERVICE}/v1/intents")\n    .json(&request)\n    .send()?\n    .json()?;\n// Keep answer["progress"], and do what answer["next"] says.`,
  };
}

export function startCurl(request: object): string {
  return postCurl(`${SERVICE}/v1/intents`, request);
}

export function readSnippets(body: object): Record<string, string> {
  return {
    curl: postCurl(`${SERVICE}/v1/read`, body),
    TypeScript: postFetch(
      "read",
      "/v1/read",
      body,
      "// read.outputs holds each output in base units, and an amount as { amount, decimals, uiAmountString, mint }."
    ),
  };
}

/// `progress` is large, and the caller sends it back unchanged, so the shown call names it.
export function continueSnippet(body: object): Snippet {
  const shown = { ...body, progress: "<progress from the last answer>" };
  const curl = (value: object) => postCurl(`${SERVICE}/v1/intents/continue`, value);

  return { shown: curl(shown), copied: curl(body) };
}

/// The local wallet builds and proves the spend. Only the caller talks to its wallet.
export function buildSnippet(spend: object, prover: string): Snippet {
  const curl = (value: object) => postCurl(`${WALLET}/shielded/build`, value);

  return { shown: curl({ spend: "<next.spend>", prover }), copied: curl({ spend, prover }) };
}

/// The signer verifies using its configured RPC sources.
/// The TypeScript library runs the Rust client's verifier, compiled to WebAssembly.
function verifySnippets(message: { typescript: string; rust: string }) {
  const rpc = REVIEW_RPC === undefined ? RPC : { primary: RPC, secondary: REVIEW_RPC };
  const rustReview =
    REVIEW_RPC === undefined ? "" : `\n    .with_signing_rpc(${JSON.stringify(REVIEW_RPC)})`;

  return {
    TypeScript: `import { Verifier } from "@intents/verifier";\nimport verifierWasm from "@intents/verifier/verifier.wasm?url";\n\n// Node passes the module's bytes to \`Verifier.load\`, in place of its URL.\nconst verifier = await Verifier.load(verifierWasm);\n${message.typescript}\n// Throws unless the transaction proves the step's message with every instruction checked.\nawait verifier.verifyMessage(message, step.message, ${JSON.stringify(rpc)});`,
    Rust: `use base64::Engine as _;\n\nlet client = intents_client::Client::new("${RPC}")${rustReview};\n${message.rust}\n// Fails unless the transaction proves the step's message with every instruction checked.\nclient.verify_message(&message, &step.message, &[], None)?;`,
  };
}

/// A plan of instructions alone: the caller compiles it to a message of any version, then verifies
/// that message.
export function compileSnippets(): Record<string, string> {
  return {
    CLI: `# Compile the instructions as a legacy, v0, or v1 transaction, then verify and send it.\nintents verify plan.json --rpc ${RPC}${REVIEW_RPC_FLAG} --version 0 --lookup-table <table>\nintents send plan.json --rpc ${RPC}${REVIEW_RPC_FLAG} --version 0 --lookup-table <table> --keypair <signer.json>`,
    ...verifySnippets({
      typescript:
        "// The message that the caller compiled, of any version.\nconst message = compiledMessage;",
      rust: "// The message that the caller compiled, of any version.\nlet message = compiled_message;",
    }),
  };
}

/// The wallet's call comes first: the local wallet verifies the transaction again, signs it with its
/// keys, and sends it. The service holds no key.
export function sendSnippets(compiled: string): Record<string, string | Snippet> {
  const verify = verifySnippets({
    typescript:
      // biome-ignore lint/security/noSecrets: a code sample, not a secret.
      "const message = Uint8Array.from(atob(step.transaction.messageBytes), (c) => c.charCodeAt(0));",
    rust: `let message = base64::engine::general_purpose::STANDARD.decode("${compiled.slice(0, 24)}…")?;`,
  });

  return {
    curl: sendCurl(compiled),
    TypeScript: verify.TypeScript,
    Rust: `${verify.Rust}\n\nlet signature = client.send_message(&message, &[&fee_payer, &owner])?;`,
    CLI: `# The client's verifier reads the registry over RPC, with no service.\nintents verify plan.json --rpc ${RPC}${REVIEW_RPC_FLAG}\nintents send plan.json --rpc ${RPC}${REVIEW_RPC_FLAG} --keypair <signer.json>`,
  };
}

export function prepareTextSnippets(wallet: string, plan: object): Record<string, string> {
  const body = { wallet, plan };

  return {
    curl: postCurl(`${SERVICE}/v1/vector-wallets/prepare`, body),
    TypeScript: postFetch(
      "prepared",
      "/v1/vector-wallets/prepare",
      body,
      "// Review prepared.text against the plan and an independent RPC before the owner signs it."
    ),
  };
}

/// The owner's wallet signs the text, and the caller sends the signature to the submit route.
export function submitTextSnippets(preview: string): Record<string, string> {
  const body = { preview: `${preview.slice(0, 24)}…`, signature: "<base64 signature>" };

  return {
    TypeScript: `const { signature } = await wallet.signMessage(new TextEncoder().encode(reviewedText));\n${postFetch(
      "submitted",
      "/v1/vector-wallets/submit",
      body,
      "// submitted.messageBytes is the transaction that runs the text. The fee payer signs and sends it."
    )}`,
  };
}
