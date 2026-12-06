// The Anchor IDL account of a program, as `anchor idl init` writes it. Its address is
// `createWithSeed(findProgramAddress([], program), "anchor:idl", program)`. Its data is an account
// discriminator, the authority, a `u32` length, then the zlib-compressed IDL.

import { fromBase64 } from "@sdp/intents-client/encoding";
import { address, createAddressWithSeed, getProgramDerivedAddress } from "@solana/kit";
import { z } from "zod";

import { multipleAccounts } from "@/devnet/rpc";

const LENGTH_OFFSET = 8 + 32;
const COMPRESSED_START = LENGTH_OFFSET + 4;
const DISCRIMINATOR_BYTES = 8;

/// A legacy IDL names an instruction in camelCase and leaves out its discriminator.
const IdlDocument = z.object({
  name: z.string().optional(),
  metadata: z.object({ name: z.string() }).optional(),
  instructions: z.array(
    z.object({ name: z.string(), discriminator: z.array(z.number()).optional() })
  ),
});

export interface ProgramIdl {
  name: string | null;
  instructions: { name: string; discriminator: Uint8Array }[];
}

async function idlAddress(program: string): Promise<string> {
  const [base] = await getProgramDerivedAddress({ programAddress: address(program), seeds: [] });

  return createAddressWithSeed({
    baseAddress: base,
    programAddress: address(program),
    seed: "anchor:idl",
  });
}

async function inflate(compressed: Uint8Array<ArrayBuffer>): Promise<string> {
  const stream = new Blob([compressed]).stream().pipeThrough(new DecompressionStream("deflate"));

  return new Response(stream).text();
}

/// Anchor's discriminator: the first 8 bytes of `sha256("global:<snake_case name>")`.
async function legacyDiscriminator(name: string): Promise<Uint8Array> {
  const snake = name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(`global:${snake}`));

  return new Uint8Array(digest).slice(0, DISCRIMINATOR_BYTES);
}

async function parsedIdl(data: string): Promise<ProgramIdl | null> {
  const bytes = fromBase64(data);
  const length = new DataView(bytes.buffer, bytes.byteOffset).getUint32(LENGTH_OFFSET, true);
  const document = IdlDocument.safeParse(
    JSON.parse(await inflate(bytes.slice(COMPRESSED_START, COMPRESSED_START + length)))
  );
  if (!document.success) return null;

  const instructions = await Promise.all(
    document.data.instructions.map(async (instruction) => ({
      name: instruction.name,
      discriminator:
        instruction.discriminator === undefined
          ? await legacyDiscriminator(instruction.name)
          : Uint8Array.from(instruction.discriminator),
    }))
  );

  return { name: document.data.metadata?.name ?? document.data.name ?? null, instructions };
}

/// The IDL of each program that publishes one, read in one call. A program without an IDL account,
/// or with one that does not parse, is absent.
export async function programIdls(programs: readonly string[]): Promise<Map<string, ProgramIdl>> {
  const addresses = await Promise.all(programs.map(idlAddress));
  const accounts = await multipleAccounts(addresses);
  const parsed = await Promise.all(
    accounts.map(async (account) =>
      account === null ? null : parsedIdl(account.data[0]).catch(() => null)
    )
  );

  return new Map(
    programs.flatMap((program, index) => {
      const idl = parsed[index];
      return idl === null || idl === undefined ? [] : [[program, idl] as const];
    })
  );
}

/// The instruction whose discriminator starts `data`, or `null`.
export function instructionName(idl: ProgramIdl, data: Uint8Array): string | null {
  const prefix = data.slice(0, DISCRIMINATOR_BYTES);

  return (
    idl.instructions.find((instruction) =>
      instruction.discriminator.every((byte, index) => prefix[index] === byte)
    )?.name ?? null
  );
}
