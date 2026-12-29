// Writes the devnet definitions tree from the organizations of `ORGANIZATIONS` in `definitions`:
//
//     node devnet/definitions.mjs [--out target/devnet/definitions] [--doppler]
//
// The RPC comes from `scripts/rpc.mjs`.
//
// The UX baseline keeps the entries of the documents that the tree keeps. `DEVNET_PROGRAMS` names
// each program that devnet holds at another address, and the tree names the devnet address.
// An organization's `organization.json` takes the keys of `devnet/organizations/<name>.json`, such
// as a pinned authority. An organization without either file gets the key that runs `apply`.
// A labels list takes the entries of `devnet/labels/<organization>/<list>.json` first.
//
// The chain decides what devnet can run, so the tree needs no list. An implementation stays when
// its recipe runs on devnet, every address it names is a program or program-owned account there,
// and every implementation it names stays. Anyone can fund any address, so an account that only
// the System program owns does not count. An interface stays when a kept document names it. Circuits stay out, because
// devnet has no Privacy Rings pool.
//
// A remote recipe stays only when `devnet/endpoints.json` names its implementation. Its URL must
// start with the local service's endpoints, and the tree names the hosted service's endpoints in its
// place.

import { createHash } from "node:crypto";
import {
  lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync,
} from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { parseArgs } from "node:util";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { resolveRpc } from "../scripts/rpc.mjs";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { fromBase58 } from "../packages/intents-client/src/encoding.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { rpcCall } from "../packages/intents-client/src/rpc.ts";

const { values: args } = parseArgs({
  options: {
    out: { type: "string", default: "target/devnet/definitions" },
    doppler: { type: "boolean" },
  },
});

const rpc = await resolveRpc("devnet");

/// The organizations that devnet publishes. Another folder of `definitions`, such as `ore.com`, stays
/// out until it is named here.
const ORGANIZATIONS = ["solana.org", "chewing.glass"];
const DEFINITIONS = "definitions";
const DEVNET_ORGANIZATIONS = "devnet/organizations";
const OFFCHAIN_RECIPES = new Set(["remote", "shielded"]);
const BASE58 = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/;
const REFERENCE = /"([a-z0-9.-]+\/[A-Za-z0-9.]+)@/g;
const MAX_ACCOUNTS_PER_CALL = 100;
const ENDPOINTS = JSON.parse(readFileSync("devnet/endpoints.json", "utf8"));
const HOSTED = new Set(ENDPOINTS.implementations);
const SYSTEM_PROGRAM = "11111111111111111111111111111111";
/// The runtime builds the instructions sysvar for each transaction, so no account holds it.
const RUNTIME_ACCOUNTS = ["Sysvar1nstructions1111111111111111111111111"];

/// Programs that devnet holds at another address. Blueshift's Vector address is absent from devnet.
const DEVNET_PROGRAMS = new Map([
  ["vectorcLBXJ2TuoKuUygkEi6FWqvBnbHDEDWoYamfjV", "AoigpuRz2TBSP2jPUPTWvxsdY9i5DMqM1GhB3vyrSWPU"],
]);
const onDevnetAddresses = (text) =>
  [...DEVNET_PROGRAMS].reduce((replaced, [mainnet, devnet]) => replaced.replaceAll(mainnet, devnet), text);

const files = (folder) =>
  readdirSync(folder).flatMap((name) => {
    const path = join(folder, name);
    return statSync(path).isDirectory() ? files(path) : path.endsWith(".json") ? [path] : [];
  });

const documents = ORGANIZATIONS.flatMap((organization) => {
  const source = join(DEFINITIONS, organization);
  return files(source).map((path) => {
    const text = onDevnetAddresses(readFileSync(path, "utf8"));
    const [folder, below] = relative(source, path).split("/");
    return { path, text, json: JSON.parse(text), organization, kind: folder === "compiled" ? below : folder };
  });
});

/// A Codama node name can hold only base58 characters, so the decoded length decides.
const isAddress = (text) => BASE58.test(text) && fromBase58(text).length === 32;

/// Every literal address in a document. Templates hold `{`, so they never match.
const addressesOf = (value) =>
  typeof value === "string"
    ? isAddress(value) ? [value] : []
    : Array.isArray(value)
      ? value.flatMap(addressesOf)
      : value && typeof value === "object"
        ? Object.entries(value)
            .filter(([key]) => key !== "cluster")
            .flatMap(([, inner]) => addressesOf(inner))
        : [];

const referencesOf = (text) => [...text.matchAll(REFERENCE)].map(([, id]) => id);

async function programOwned(addresses) {
  const chunks = Array.from({ length: Math.ceil(addresses.length / MAX_ACCOUNTS_PER_CALL) }, (_, index) =>
    addresses.slice(index * MAX_ACCOUNTS_PER_CALL, (index + 1) * MAX_ACCOUNTS_PER_CALL),
  );
  const answers = await Promise.all(
    chunks.map(async (chunk) => {
      const result = await rpcCall(
        rpc,
        "getMultipleAccounts",
        [chunk, { encoding: "base64", dataSlice: { offset: 0, length: 0 } }],
        (answer) => answer,
      );

      return chunk.filter((_, index) => {
        const account = result.value[index];
        return account !== null && (account.executable || account.owner !== SYSTEM_PROGRAM);
      });
    }),
  );

  return new Set([...answers.flat(), ...RUNTIME_ACCOUNTS]);
}

const implementations = documents.filter((document) => document.kind === "implementations");
const named = [...new Set(documents.flatMap((document) => addressesOf(document.json)))].filter(
  (address) => !RUNTIME_ACCOUNTS.includes(address),
);
const onDevnet = await programOwned(named);

const hosted = ({ json }) => json.recipe?.kind === "remote" && HOSTED.has(json.id);
const runsOnDevnet = (document) => hosted(document) || !OFFCHAIN_RECIPES.has(document.json.recipe?.kind);
const runnable = implementations.filter(
  (document) => runsOnDevnet(document) && addressesOf(document.json).every((address) => onDevnet.has(address)),
);

/// The hosted service's URL in place of the local service's.
const withHostedEndpoint = (json) => {
  if (json.recipe?.kind !== "remote") return json;

  if (!json.recipe.url.startsWith(ENDPOINTS.local)) {
    throw new Error(`${json.id} names ${json.recipe.url}, which is not under ${ENDPOINTS.local}`);
  }

  const url = `${ENDPOINTS.hosted}${json.recipe.url.slice(ENDPOINTS.local.length)}`;

  return { ...json, recipe: { ...json.recipe, url } };
};

/// Drops an implementation that names a dropped implementation, until none does.
const keep = (kept) => {
  const ids = new Set(kept.map(({ json }) => json.id));
  const isImplementation = (id) => implementations.some(({ json }) => json.id === id);
  const next = kept.filter(({ text }) => referencesOf(text).every((id) => !isImplementation(id) || ids.has(id)));

  return next.length === kept.length ? kept : keep(next);
};

const keptImplementations = keep(runnable);
const keptIds = new Set(keptImplementations.map(({ json }) => json.id));
const referenced = new Set(keptImplementations.flatMap(({ text }) => referencesOf(text)));
const keptInterfaces = documents.filter(
  ({ kind, json }) => kind === "interfaces" && referenced.has(json.id),
);

const withKeptApprovals = (json) =>
  json.index?.approvals
    ? {
        ...json,
        index: {
          ...json.index,
          approvals: Object.fromEntries(Object.entries(json.index.approvals).filter(([id]) => keptIds.has(id))),
        },
      }
    : json;

/// A list keeps its entries that devnet holds, and takes the entries of `devnet/labels` for the same
/// list first. A devnet entry replaces a source entry of the same address or label, such as devnet's
/// USDC mint in place of mainnet's.
const DEVNET_LABELS = "devnet/labels";
const overlayOf = (organization, path) => {
  const overlay = join(DEVNET_LABELS, organization, relative(join(DEFINITIONS, organization, "labels"), path));
  return statSync(overlay, { throwIfNoEntry: false }) ? JSON.parse(readFileSync(overlay, "utf8")).labels : [];
};
const withDevnetLabels = (organization, path, json) => {
  const overlay = overlayOf(organization, path);
  const replaced = (entry) => overlay.some(({ address, label }) => address === entry.address || label === entry.label);
  const kept = json.labels.filter((entry) => onDevnet.has(entry.address) && !replaced(entry));

  return { ...json, labels: [...overlay, ...kept] };
};

/// Each organization's `organization.json` with the keys of its devnet file. An organization without
/// either file gets none, so `apply` gives it the authority that signs.
const organizationFiles = ORGANIZATIONS.flatMap((organization) => {
  const read = (path) => statSync(path, { throwIfNoEntry: false }) && JSON.parse(readFileSync(path, "utf8"));
  const path = join(DEFINITIONS, organization, "organization.json");
  const source = read(path);
  const devnet = read(join(DEVNET_ORGANIZATIONS, `${organization}.json`));

  return source || devnet ? [{ path, json: { ...source, ...devnet } }] : [];
});

/// Each organization's `retired.json`. A replacement that the tree leaves out is dropped, because
/// `lint` refuses a replacement that the tree does not hold, and the plan then deprecates the
/// retired interface without one.
const keptInterfaceIds = new Set(keptInterfaces.map(({ json }) => json.id));
const retiredFiles = ORGANIZATIONS.flatMap((organization) => {
  const path = join(DEFINITIONS, organization, "retired.json");
  if (!statSync(path, { throwIfNoEntry: false })) return [];

  const retired = JSON.parse(readFileSync(path, "utf8"));
  const interfaces = Object.fromEntries(
    Object.entries(retired.interfaces ?? {}).map(([id, { replacedBy }]) => [
      id,
      replacedBy !== undefined && keptInterfaceIds.has(replacedBy) ? { replacedBy } : {},
    ]),
  );

  return [{ path, json: { interfaces, implementations: retired.implementations ?? [] } }];
});

/// The UX baseline's entries of the documents that the tree keeps. `lint` refuses an entry of a
/// document that the tree does not hold (`tooling/cli/src/definitions/ux_baseline.rs`).
const UX_BASELINE = join(DEFINITIONS, "ux-baseline.json");
const keptKeys = new Set([...keptInterfaces, ...keptImplementations].map(({ json }) => `${json.id}@${json.version}`));
const uxBaseline = statSync(UX_BASELINE, { throwIfNoEntry: false })
  ? [
      {
        path: UX_BASELINE,
        json: Object.fromEntries(
          Object.entries(JSON.parse(readFileSync(UX_BASELINE, "utf8"))).filter(([key]) => keptKeys.has(key)),
        ),
      },
    ]
  : [];

const written = [
  ...organizationFiles,
  ...retiredFiles,
  ...uxBaseline,
  ...keptInterfaces.map((document) => ({ ...document, json: withKeptApprovals(document.json) })),
  ...keptImplementations.map((document) => ({
    ...document,
    json: { ...withHostedEndpoint(withKeptApprovals(document.json)), cluster: "devnet" },
  })),
  ...documents
    .filter(({ kind }) => kind === "labels")
    .map((document) => ({ ...document, json: withDevnetLabels(document.organization, document.path, document.json) })),
];

const MANIFEST = ".intents-devnet-generated.json";

function treeEntries(directory, root = directory) {
  return readdirSync(directory, { withFileTypes: true })
    .sort((left, right) => left.name.localeCompare(right.name))
    .flatMap((entry) => {
      const path = join(directory, entry.name);
      const name = relative(root, path);
      if (entry.isDirectory()) return [{ name }, ...treeEntries(path, root)];
      if (entry.isFile() && name === MANIFEST) return [];
      if (entry.isFile()) return [{ name, sha256: createHash("sha256").update(readFileSync(path)).digest("hex") }];

      throw new Error(`The output tree has an unsupported entry at ${path}`);
    });
}

function generatedTree(directory) {
  const stat = lstatSync(directory, { throwIfNoEntry: false });
  if (!stat) return false;

  if (!stat.isDirectory() || !lstatSync(join(directory, MANIFEST), { throwIfNoEntry: false })?.isFile()) {
    throw new Error(`The output path is not a generated tree: ${directory}`);
  }

  const manifest = JSON.parse(readFileSync(join(directory, MANIFEST), "utf8"));
  const entries = treeEntries(directory);
  if (manifest.version !== 1 || JSON.stringify(manifest.entries) !== JSON.stringify(entries)) {
    throw new Error(`The output tree differs from its manifest: ${directory}`);
  }

  return true;
}

function publish(out, documents) {
  mkdirSync(dirname(out), { recursive: true });
  const work = mkdtempSync(join(dirname(out), ".devnet-definitions-"));
  const stage = join(work, "next");
  const backup = join(work, "previous");
  let saved = false;

  try {
    mkdirSync(stage);
    for (const { path, json } of documents) {
      const target = join(stage, relative(DEFINITIONS, path));
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, `${JSON.stringify(json, null, 2)}\n`);
    }

    const entries = treeEntries(stage);
    writeFileSync(join(stage, MANIFEST), JSON.stringify({ version: 1, entries }));

    if (generatedTree(out)) {
      renameSync(out, backup);
      saved = true;
    }

    renameSync(stage, out);
    saved = false;
  } finally {
    if (saved) renameSync(backup, out);
    rmSync(work, { recursive: true });
  }
}

publish(resolve(args.out), written);

const organizationOf = ({ json }) => json.id.split("/")[0];
for (const organization of ORGANIZATIONS) {
  const count = (list) => list.filter((document) => organizationOf(document) === organization).length;
  console.log(
    `wrote ${count(keptInterfaces)} interfaces and ${count(keptImplementations)} implementations to ${join(args.out, organization)}`,
  );
}

const dropped = implementations.filter(({ json }) => !keptIds.has(json.id)).map(({ json }) => json.id);
console.log(`left out ${dropped.length} implementations: ${dropped.join(", ")}`);
