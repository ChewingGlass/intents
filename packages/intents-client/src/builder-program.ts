// The facts of a builder program, as the service reads them from the chain, and its verified-build
// status, as the verification service states it. They are information for the owner. No client
// decision reads them.

import { z } from "zod";

import type {
  BuilderProgram,
  Deployment,
  StepBuilder,
  Upgrade,
  VerifiedBuild,
} from "#/service-types";

const UpgradeSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("upgradeable"), authority: z.string() }),
  z.object({ kind: z.literal("immutable") }),
]) satisfies z.ZodType<Upgrade>;

const DeploymentSchema = z.object({
  programData: z.string(),
  deploySlot: z.number(),
  upgrade: UpgradeSchema,
  executableHash: z.string(),
}) satisfies z.ZodType<Deployment>;

const VerifiedBuildSchema = z.discriminatedUnion("status", [
  z.object({
    status: z.literal("verified"),
    repository: z.string(),
    commit: z.string().nullable(),
    verifiedHash: z.string(),
  }),
  z.object({ status: z.literal("unverified") }),
  z.object({ status: z.literal("notChecked"), reason: z.string() }),
]) satisfies z.ZodType<VerifiedBuild>;

export const BuilderProgramSchema = z.object({
  program: z.string(),
  deployment: DeploymentSchema.nullable(),
  verifiedBuild: VerifiedBuildSchema,
}) satisfies z.ZodType<BuilderProgram>;

export const StepBuilderSchema = z.object({
  implementation: z.string(),
  builder: BuilderProgramSchema,
}) satisfies z.ZodType<StepBuilder>;

/// The pin of an implementation version: the builder program and the deploy slot that its index
/// accepts.
export const BuilderPinSchema = z.object({ program: z.string(), deploymentSlot: z.number() });

export type BuilderPin = z.infer<typeof BuilderPinSchema>;

/// The repository as a link, when it is an `https://` URL. A page shows any other text as text.
export function repositoryLink(repository: string): string | null {
  if (!repository.startsWith("https://")) return null;

  try {
    return new URL(repository).protocol === "https:" ? repository : null;
  } catch {
    return null;
  }
}

/// Where a verified build's source is: a GitHub repository at the verified commit, else the
/// repository itself. `null` when the repository is not an `https://` URL.
export function sourceLink(repository: string, commit: string | null): string | null {
  const link = repositoryLink(repository);
  if (link === null) return null;

  const url = new URL(link);
  const parts = url.pathname.split("/").filter((part) => part !== "");
  const [owner, name] = parts;
  const pinnable = commit !== null && /^[0-9a-f]{7,40}$/.test(commit) && parts.length === 2;
  if (url.hostname !== "github.com" || owner === undefined || name === undefined || !pinnable)
    return link;

  return `https://github.com/${owner}/${name.replace(/\.git$/, "")}/tree/${commit}`;
}

/// What a "Source verified" badge means. It states what the check proves, and no more.
export const SOURCE_VERIFIED_TEXT =
  "The verification service built this program from its public source code, and the build matches the deployed program. This does not mean that the code is audited or safe.";
