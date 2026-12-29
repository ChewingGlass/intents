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

/// The commit as a link into an `https://` GitHub repository, else `null`.
export function commitLink(repository: string, commit: string | null): string | null {
  const link = repositoryLink(repository);
  if (link === null || commit === null || !/^[0-9a-f]{7,40}$/.test(commit)) return null;

  const url = new URL(link);
  const [owner, name] = url.pathname.split("/").filter((part) => part !== "");
  if (url.hostname !== "github.com" || owner === undefined || name === undefined) return null;

  return `https://github.com/${owner}/${name.replace(/\.git$/, "")}/commit/${commit}`;
}
