// The live mode's sources: the intents service, the devnet RPC, and a devnet vault. It reads only.
// It sends no transaction and asks the service for no plan, so it never asks for a signature.

import {
  type InterfaceDefinition,
  type LabelEntry,
  post,
  serviceClient,
} from "@intents/client/service";
import { z } from "zod";

import type { Holding } from "#/model/holdings";
import type { Offered, OfferedImplementation } from "#/model/offered";
import type { CommandWallet, Validator } from "#/model/wallet";
import type { RawService } from "./tape";

const SOL_MINT = "11111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a public program address.
const TOKEN_PROGRAM = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
// biome-ignore lint/security/noSecrets: a public program address.
const TOKEN_2022_PROGRAM = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
const LAMPORTS_DECIMALS = 9;
/// A walk offers the first validators by vote address, so two recordings name the same ones.
const VALIDATORS = 3;

export interface LiveSource {
  service: string;
  rpc: string;
  vault: string;
  organizations: string[];
  /// The symbol of each held mint that no organization list labels, as the page reads its metadata.
  symbols: Record<string, string>;
}

const rpcCall = (rpc: string, method: string, params: unknown[]) =>
  post(rpc, "", { jsonrpc: "2.0", id: 1, method, params }, z.object({ result: z.unknown() })).then(
    (answer) => answer.result
  );

const MintAccount = z.object({ value: z.object({ data: z.tuple([z.string(), z.string()]) }) });

async function rpcMintDecimals(rpc: string, mint: string): Promise<number> {
  if (mint === SOL_MINT) return LAMPORTS_DECIMALS;

  const found = MintAccount.parse(
    await rpcCall(rpc, "getAccountInfo", [mint, { encoding: "base64" }])
  );
  const decimals = Buffer.from(found.value.data[0], "base64")[44];
  if (decimals === undefined) throw new Error(`${mint} is no mint`);

  return decimals;
}

export function liveService(source: LiveSource): RawService {
  const client = serviceClient(source.service);

  return {
    matches: client.matches,
    read: async (read) => {
      const [answer] = (await client.reads([read])).reads;
      if (answer === undefined) throw new Error("the service answered no read");
      return answer;
    },
    implementationDocument: (id, version) =>
      client.implementationVersion(id, version).then((published) => published.document),
    mintDecimals: (mint) => rpcMintDecimals(source.rpc, mint),
    proposalRent: client.proposalRent,
  };
}

/// What the registry offers the organizations, as the wallet's `discover` reads it.
export async function liveOffered(source: LiveSource): Promise<Offered> {
  const client = serviceClient(source.service);
  const registry = await client.registry();
  const chosen = (id: string) => source.organizations.includes(id.split("/")[0] ?? "");
  const approved = registry.implementations.flatMap((listed) =>
    listed.approved &&
    listed.deprecation === null &&
    listed.interface !== null &&
    listed.shown !== null &&
    chosen(listed.id) &&
    chosen(listed.interface)
      ? [{ id: listed.interface, implementation: { id: listed.id, version: listed.shown } }]
      : []
  );
  const withInputs = await Promise.all(
    approved.map(async ({ id, implementation }) => {
      const published = await client.implementationVersion(
        implementation.id,
        implementation.version
      );
      const inputs = published.document.inputs ?? [];
      return {
        id,
        implementation: inputs.length === 0 ? implementation : { ...implementation, inputs },
      };
    })
  );
  const implementations = new Map<string, OfferedImplementation[]>();
  for (const { id, implementation } of withInputs)
    implementations.set(id, [...(implementations.get(id) ?? []), implementation]);

  const definitions: InterfaceDefinition[] = await Promise.all(
    registry.interfaces
      .filter((entry) => implementations.has(entry.id) && entry.shown !== null)
      .map((entry) =>
        client.interfaceVersion(entry.id, entry.shown ?? "").then((published) => published.document)
      )
  );
  const names = [...new Set(definitions.flatMap((definition) => definition.suggestions ?? []))];
  const lists = await Promise.all(
    names.map(async (name) => [name, (await client.labelList(name)).entries] as const)
  );

  return {
    definitions: new Map(definitions.map((definition) => [definition.id, definition])),
    implementations,
    lists: new Map<string, LabelEntry[]>(lists),
    organizations: registry.organizations.map((organization) => organization.name),
  };
}

const TokenAccounts = z.object({
  value: z.array(
    z.object({
      account: z.object({
        data: z.object({
          parsed: z.object({
            info: z.object({
              mint: z.string(),
              tokenAmount: z.object({ amount: z.string(), decimals: z.number() }),
            }),
          }),
        }),
      }),
    })
  ),
});
const Balance = z.object({ value: z.number() });
const VoteAccounts = z.object({
  current: z.array(z.object({ votePubkey: z.string(), commission: z.number() })),
});

function holdingOf(mint: string, units: bigint, decimals: number, symbol: string): Holding {
  const scale = 10 ** decimals;
  return {
    mint,
    symbol,
    name: symbol,
    decimals,
    amount: Number(units) / scale,
    units: units.toString(),
  };
}

async function liveHoldings(source: LiveSource, offered: Offered): Promise<Holding[]> {
  const labels = new Map(
    [...offered.lists.values()]
      .flat()
      .filter((entry) => entry.kind === "mint")
      .map((entry) => [entry.address, entry.label])
  );
  const lamports = Balance.parse(await rpcCall(source.rpc, "getBalance", [source.vault])).value;
  const tokens = await Promise.all(
    [TOKEN_PROGRAM, TOKEN_2022_PROGRAM].map(async (programId) =>
      TokenAccounts.parse(
        await rpcCall(source.rpc, "getTokenAccountsByOwner", [
          source.vault,
          { programId },
          { encoding: "jsonParsed" },
        ])
      ).value.map((entry) => entry.account.data.parsed.info)
    )
  );
  const held = tokens
    .flat()
    .filter((info) => BigInt(info.tokenAmount.amount) > 0n)
    .map((info) => {
      const symbol = source.symbols[info.mint] ?? labels.get(info.mint) ?? info.mint.slice(0, 4);
      return holdingOf(
        info.mint,
        BigInt(info.tokenAmount.amount),
        info.tokenAmount.decimals,
        symbol
      );
    });

  return [holdingOf(SOL_MINT, BigInt(lamports), LAMPORTS_DECIMALS, "SOL"), ...held];
}

async function liveValidators(rpc: string): Promise<Validator[]> {
  const accounts = VoteAccounts.parse(await rpcCall(rpc, "getVoteAccounts", []));
  return [...accounts.current]
    .sort((left, right) => left.votePubkey.localeCompare(right.votePubkey))
    .slice(0, VALIDATORS)
    .map((account) => ({ vote: account.votePubkey, commission: account.commission }));
}

/// The vault as the page reads it. A walk reads no stake account, position or multisig, so an
/// action that needs one is listed as blocked by the vault's state.
export async function liveWallet(source: LiveSource, offered: Offered): Promise<CommandWallet> {
  const client = serviceClient(source.service);
  const book = await client.book(source.vault);

  return {
    vault: source.vault,
    holdings: await liveHoldings(source, offered),
    multisigs: [],
    validators: await liveValidators(source.rpc),
    stakes: [],
    positions: [],
    book: book.entries.map((entry) => ({
      name: entry.label,
      address: entry.address,
      kind: entry.kind,
    })),
    offered,
  };
}
