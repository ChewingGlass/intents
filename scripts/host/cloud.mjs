// The GCP half of `scripts/host.mjs`: the ownership check, the project's resources, the secrets and
// the Cloud Run service. Every gcloud call runs under the configuration `host.gcloudConfig` and the
// project `host.project`, whatever gcloud has active.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const APIS = [
  "run.googleapis.com",
  "artifactregistry.googleapis.com",
  "secretmanager.googleapis.com",
  "billingbudgets.googleapis.com",
];
const SECRETS = ["devnet-rpc", "kora-api-key", "kora-fee-payer"];
const SERVICE = "intents-service";
const READY_MS = 180_000;

const formatValue = (field) => `--format=value(${field})`;

/// Runs gcloud and returns its trimmed stdout. A call that `changes` prints and does nothing in a
/// dry run. `input` goes to stdin, so a secret never shows in `ps`.
export function gcloud(host, args, { changes = false, input } = {}) {
  if (changes && host.dryRun) {
    console.log(`  would run gcloud ${args.join(" ")}`);
    return "";
  }

  try {
    return execFileSync(host.gcloud, args, {
      encoding: "utf8",
      input,
      stdio: ["pipe", "pipe", "pipe"],
      env: {
        ...process.env,
        CLOUDSDK_ACTIVE_CONFIG_NAME: host.gcloudConfig,
        CLOUDSDK_CORE_PROJECT: host.project,
      },
    }).trim();
  } catch (error) {
    const detail = String(error.stderr ?? error.message)
      .trim()
      .split("\n")
      .slice(-3)
      .join(" ");
    throw new Error(`gcloud ${args.slice(0, 3).join(" ")} failed: ${detail}`);
  }
}

/// True when gcloud finds the resource. A describe that fails for another reason also gives false,
/// and the create after it then reports that reason.
function exists(host, args) {
  try {
    gcloud(host, args);
    return true;
  } catch {
    return false;
  }
}

/// Refuses a project or a billing account under an organization or a folder.
export function checkOwnership(host) {
  const parent = gcloud(host, ["projects", "describe", host.project, formatValue("parent.id")]);
  if (parent !== "") throw new Error(`${host.project} sits under ${parent}. Host refuses it.`);

  const billing = gcloud(host, [
    "billing",
    "projects",
    "describe",
    host.project,
    formatValue("billingAccountName"),
  ]);
  if (billing === "") throw new Error(`${host.project} has no billing account`);

  const billingParent = gcloud(host, [
    "billing",
    "accounts",
    "describe",
    billing.replace("billingAccounts/", ""),
    formatValue("parent"),
  ]);
  if (billingParent !== "")
    throw new Error(`the billing account of ${host.project} belongs to ${billingParent}`);

  console.log(
    `${host.project}: no organization, billing ${billing.replace("billingAccounts/", "")}`
  );
}

/// Removes every project role of the default compute account. No container runs as that account.
function removeComputeRoles(host) {
  const number = gcloud(host, ["projects", "describe", host.project, formatValue("projectNumber")]);
  const member = `serviceAccount:${number}-compute@developer.gserviceaccount.com`;
  const roles = gcloud(host, [
    "projects",
    "get-iam-policy",
    host.project,
    "--flatten=bindings[].members",
    `--filter=bindings.members:${member}`,
    formatValue("bindings.role"),
  ])
    .split("\n")
    .filter(Boolean);

  for (const role of roles) {
    gcloud(
      host,
      [
        "projects",
        "remove-iam-policy-binding",
        host.project,
        `--member=${member}`,
        `--role=${role}`,
        "--condition=None",
      ],
      { changes: true }
    );
    console.log(`  removed ${role} from the default compute account`);
  }
}

export function setup(host) {
  gcloud(host, ["services", "enable", ...APIS], { changes: true });

  const repository = [
    "artifacts",
    "repositories",
    "describe",
    "intents",
    `--location=${host.region}`,
  ];
  if (!exists(host, repository))
    gcloud(
      host,
      [
        "artifacts",
        "repositories",
        "create",
        "intents",
        "--repository-format=docker",
        `--location=${host.region}`,
      ],
      { changes: true }
    );

  const account = host.runtimeAccount.split("@")[0];
  if (!exists(host, ["iam", "service-accounts", "describe", host.runtimeAccount]))
    gcloud(
      host,
      [
        "iam",
        "service-accounts",
        "create",
        account,
        "--display-name=Bunker service runtime, no project roles",
      ],
      { changes: true }
    );

  removeComputeRoles(host);

  for (const secret of SECRETS) {
    if (!exists(host, ["secrets", "describe", secret]))
      gcloud(host, ["secrets", "create", secret, "--replication-policy=automatic"], {
        changes: true,
      });

    gcloud(
      host,
      [
        "secrets",
        "add-iam-policy-binding",
        secret,
        `--member=serviceAccount:${host.runtimeAccount}`,
        "--role=roles/secretmanager.secretAccessor",
      ],
      { changes: true }
    );
  }

  console.log(`  ${host.runtimeAccount} reads ${SECRETS.join(", ")} and holds no project role`);
}

/// Adds a version to each secret whose value changed, and destroys the versions before it. Secret
/// Manager's free tier holds six active versions.
export function syncSecrets(host) {
  for (const [secret, value] of Object.entries(host.secrets)) {
    let current;
    try {
      current = gcloud(host, ["secrets", "versions", "access", "latest", `--secret=${secret}`]);
    } catch {
      current = undefined;
    }

    if (current === value) {
      console.log(`  ${secret} is current`);
      continue;
    }

    if (host.dryRun) {
      console.log(`  would add a version to ${secret} and destroy the versions before it`);
      continue;
    }

    gcloud(host, ["secrets", "versions", "add", secret, "--data-file=-"], { input: value });
    const older = gcloud(host, [
      "secrets",
      "versions",
      "list",
      secret,
      "--filter=state:ENABLED",
      "--sort-by=~createTime",
      formatValue("name"),
    ])
      .split("\n")
      .filter(Boolean)
      .slice(1);
    for (const version of older)
      gcloud(host, ["secrets", "versions", "destroy", version, `--secret=${secret}`, "--quiet"]);

    console.log(
      `  ${secret} has a new version${older.length > 0 ? `, ${older.length} older destroyed` : ""}`
    );
  }
}

/// The manifest with the pushed digests and this project in place of its placeholders.
function renderManifest(host, images) {
  const template = readFileSync(join(host.repo, "tooling/service/cloud-run.yaml"), "utf8");
  const manifest = template
    .replace(
      "REGION-docker.pkg.dev/PROJECT/intents/intents-service@sha256:DIGEST",
      images.service
    )
    .replace("REGION-docker.pkg.dev/PROJECT/intents/intents-kora@sha256:DIGEST", images.kora)
    .replace("bunker-runtime@PROJECT.iam.gserviceaccount.com", host.runtimeAccount);

  const unfilled = manifest
    .split("\n")
    .filter((line) => !line.trimStart().startsWith("#") && /PROJECT|DIGEST|REGION-/.test(line));
  if (unfilled.length > 0)
    throw new Error(`the manifest still holds placeholders: ${unfilled.join(" | ")}`);

  return manifest;
}

export function serviceUrl(host) {
  return gcloud(host, [
    "run",
    "services",
    "describe",
    SERVICE,
    `--region=${host.region}`,
    formatValue("status.url"),
  ]);
}

async function waitForHealth(url) {
  const deadline = Date.now() + READY_MS;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${url}/health`, { signal: AbortSignal.timeout(10_000) });
      if (response.ok) return;
    } catch {
      // The instance is still starting.
    }

    await sleep(3000);
  }

  throw new Error(`${url}/health did not answer 200 in ${READY_MS / 1000}s`);
}

export async function deployService(host) {
  const imagesFile = join(host.state, "images.json");
  let images;
  try {
    images = JSON.parse(readFileSync(imagesFile, "utf8"));
  } catch {
    throw new Error(`no ${imagesFile}. Run the images phase first.`);
  }

  if (images.revision !== host.revision.commit)
    throw new Error(
      `the images are of ${images.revision} and HEAD is ${host.revision.commit}. Run the images phase first.`
    );

  if (images.dirty && !host.allowDirty)
    throw new Error(
      "the images were built from a working tree with changes. Run the images phase on a clean tree, or pass --dirty."
    );

  const manifestFile = join(host.state, "cloud-run.yaml");
  writeFileSync(manifestFile, renderManifest(host, images));
  console.log(`  service ${images.service}\n  kora    ${images.kora}\n  from ${images.revision}`);

  gcloud(host, ["run", "services", "replace", manifestFile, `--region=${host.region}`], {
    changes: true,
  });
  gcloud(
    host,
    [
      "run",
      "services",
      "add-iam-policy-binding",
      SERVICE,
      `--region=${host.region}`,
      "--member=allUsers",
      "--role=roles/run.invoker",
    ],
    { changes: true }
  );
  if (host.dryRun) return;

  const url = serviceUrl(host);
  await waitForHealth(url);
  console.log(`  ${url}/health answers`);
}
