// The intent that each action asks the service for, from the slots the person filled. The service
// picks the implementation where the action leaves it open, such as the token program of a send.

import {
  type Action,
  CORE_MAX_FEE,
  coinOf,
  contact,
  NATIVE_STAKE_IMPLEMENTATION,
  offeredStakeTarget,
  type Slots,
  stakeOf,
  type WalletState,
} from "@/data";
import { utf8 } from "@/devnet/bytes";
import type { FeePayer } from "@/devnet/fee-payer";
import { genericIntent } from "@/devnet/generic-request";
import { caretRange, type IntentRequest } from "@/devnet/intent";
import { addMemberIntent, proposeIntent, voteIntent } from "@/devnet/multisig-requests";
import { newKey } from "@/devnet/new-key";
import {
  curveBuyMinimum,
  curveSellMinimum,
  launchMinimum,
  marinadeMinimum,
  reserveDepositMinimum,
  reserveRedemption,
  stakePoolMinimum,
  units,
  whirlpoolMinimum,
} from "@/devnet/quotes";
import { rentExemption } from "@/devnet/rpc";
import type { NewKey } from "@/devnet/send";
import { updateStakePoolIfStale } from "@/devnet/stake-pool-update";
import { LIQUID_STAKE_INTERFACE, reserveFor } from "@/positions";
import { PROVIDERS, type ProviderId, providerOf } from "@/providers";
import { COIN_DECIMALS } from "@/pump";
import { isKnown, poolFor, SOL_MINT, TOKEN_PROGRAM, TOKENS } from "@/tokens";

const SOL_DECIMALS = TOKENS.SOL.decimals;
const SPL_STAKE_POOL = "chewing.glass/splStakePool.liquid@1.0.0";

/// An intent, with the keys that the page made for the accounts it creates, and the outputs that
/// the page knows before the plan, which the guarantees name.
export interface PlannedIntent {
  intent: IntentRequest;
  newKeys: NewKey[];
  outputs: Record<string, string>;
}

/// Every amount goes in base units, which each interface takes whether or not it knows the mint's
/// decimals.
function baseUnits(amount: string, decimals: number): string {
  return units(amount, decimals).toString();
}

/// The caret range of an id that names an exact version, such as `x@1.0.0` as `x@^1`.
function caret(id: string): string {
  const [name = "", version = "1"] = id.split("@");

  return caretRange(name, version);
}

async function stakeIntent(
  slots: Slots,
  wallet: WalletState,
  action: Action,
  payer: FeePayer
): Promise<IntentRequest | null> {
  const target = offeredStakeTarget(wallet, slots.stakeWith);
  if (target === undefined) return null;

  if (target.kind === "validator") {
    return {
      interface: action.interface,
      implementation: caret(NATIVE_STAKE_IMPLEMENTATION),
      inputs: {
        owner: wallet.vault,
        validator: target.vote,
        amount: baseUnits(slots.amount, SOL_DECIMALS),
      },
    };
  }

  // A deposit into a pool behind the current epoch fails, and the update also moves its rate.
  if (target.implementation === SPL_STAKE_POOL) await updateStakePoolIfStale(target.address, payer);

  const lamports = units(slots.amount, SOL_DECIMALS);
  const minimum =
    target.name === "Marinade"
      ? await marinadeMinimum(target.address, lamports)
      : await stakePoolMinimum(target.address, lamports);

  return {
    interface: LIQUID_STAKE_INTERFACE,
    implementation: caret(target.implementation),
    inputs: {
      owner: wallet.vault,
      pool: target.address,
      amount: baseUnits(slots.amount, SOL_DECIMALS),
      minOut: minimum.toString(),
    },
  };
}

/// Pump.fun's first buy of a new coin. The coin's mint is a key that the page makes for it.
async function launchIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<PlannedIntent | null> {
  if (providerOf(action, slots, wallet)?.id !== "pumpFunLaunch") return null;

  const mint = await newKey();
  const lamports = units(slots.amount, SOL_DECIMALS);
  const intent = {
    interface: action.interface,
    implementation: caret(PROVIDERS.pumpFunLaunch.implementation),
    inputs: {
      creator: wallet.vault,
      mint: mint.address,
      name: slots.name.trim(),
      symbol: slots.symbol,
      uri: `${location.origin}/metadata/token.json`,
      quote: SOL_MINT,
      amount: lamports.toString(),
      minTokens: (await launchMinimum(lamports)).toString(),
    },
  };

  return { intent, newKeys: [mint], outputs: {} };
}

/// The decimals of a token that the vault creates, unless the command says otherwise.
const CREATED_DECIMALS = "6";
const CLASSIC_MINT_BYTES = 82;
/// A Token-2022 mint with a metadata pointer and its metadata, before the name, symbol and uri.
const TOKEN_2022_MINT_BYTES = 319;
/// Token Metadata's largest metadata account, and its fee for a new one, as of December 2026.
const TOKEN_METADATA_BYTES = 679;
const TOKEN_METADATA_FEE = 10_000_000n;

/// A token that the vault creates, with its first supply minted to the vault. The mint is a key
/// that the page makes for it. A Token-2022 mint holds its own metadata, so its rent grows with the
/// name, the symbol and the uri. A classic mint's metadata is a Token Metadata account.
async function createTokenIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<PlannedIntent | null> {
  const provider = providerOf(action, slots, wallet);
  if (provider === undefined) return null;

  const mint = await newKey();
  const name = slots.name.trim();
  const uri = `${location.origin}/metadata/token.json`;
  const classic = provider.id === "splTokenCreate";
  const metadataBytes = [name, slots.symbol, uri].reduce((sum, text) => sum + utf8(text).length, 0);
  const decimals = Number(slots.values.decimals ?? CREATED_DECIMALS);
  const [mintRent, metadataRent] = await Promise.all([
    rentExemption(classic ? CLASSIC_MINT_BYTES : TOKEN_2022_MINT_BYTES + metadataBytes),
    classic ? rentExemption(TOKEN_METADATA_BYTES) : Promise.resolve(0n),
  ]);
  const maxCost = classic ? mintRent + metadataRent + TOKEN_METADATA_FEE : mintRent;
  const intent = {
    interface: action.interface,
    implementation: caret(provider.implementation),
    inputs: {
      creator: wallet.vault,
      mint: mint.address,
      name,
      symbol: slots.symbol,
      uri,
      decimals: String(decimals),
      supply: baseUnits(slots.amount, decimals),
      mintRent: mintRent.toString(),
      maxCost: maxCost.toString(),
      mintAuthority: authority(slots.values.mintAuthority, wallet.vault, wallet),
      freezeAuthority: authority(slots.values.freezeAuthority, null, wallet),
    },
  };

  return { intent, newKeys: [mint], outputs: { sol: SOL_MINT } };
}

/// An optional authority as the command states it: "none" leaves it empty, a contact's name gives
/// its address, and no value gives `fallback`.
function authority(stated: string | undefined, fallback: string | null, wallet: WalletState) {
  if (stated === undefined || stated === "") return fallback;
  if (stated.toLowerCase() === "none") return null;

  return contact(stated, wallet)?.address ?? stated;
}

/// More of a token whose mint authority is the vault, under the mint's own token program.
function mintTokenIntent(action: Action, slots: Slots, wallet: WalletState): IntentRequest | null {
  const holding = wallet.holdings.find((candidate) => candidate.symbol === slots.token);
  const token = wallet.mintable.find((candidate) => candidate.mint === holding?.mint);
  if (holding === undefined || token === undefined) return null;

  return {
    interface: action.interface,
    implementation:
      token.program === TOKEN_PROGRAM
        ? "chewing.glass/splToken.mint@^1"
        : "chewing.glass/token2022.mint@^1",
    inputs: {
      authority: wallet.vault,
      mint: token.mint,
      to: contact(slots.recipient, wallet)?.address ?? slots.recipient,
      amount: baseUnits(slots.amount, holding.decimals),
    },
  };
}

/// The rent that a Token Metadata NFT needs: its mint, metadata, master edition and token account.
/// Rent is linear in an account's size plus its storage overhead, so one call prices all four.
const NFT_ACCOUNTS = 4;
const ACCOUNT_STORAGE_OVERHEAD = 128;
const MASTER_EDITION_BYTES = 282;
const TOKEN_ACCOUNT_BYTES = 165;
const NFT_RENT_BYTES =
  CLASSIC_MINT_BYTES +
  TOKEN_METADATA_BYTES +
  MASTER_EDITION_BYTES +
  TOKEN_ACCOUNT_BYTES +
  (NFT_ACCOUNTS - 1) * ACCOUNT_STORAGE_OVERHEAD;

/// The most SOL that the collectible's owner pays. Core takes its fee. Token Metadata takes its
/// fee and the rent of the accounts it creates.
async function collectibleMaxPrice(provider: ProviderId): Promise<bigint> {
  return provider === "tokenMetadata"
    ? (await rentExemption(NFT_RENT_BYTES)) + TOKEN_METADATA_FEE
    : units(String(CORE_MAX_FEE), SOL_DECIMALS);
}

/// A collectible that the vault owns, as a Metaplex Core asset or a Token Metadata NFT. The asset is
/// a key that the page makes for it.
async function mintIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<PlannedIntent | null> {
  const provider = providerOf(action, slots, wallet);
  if (provider === undefined) return null;

  const [asset, maxPrice] = await Promise.all([newKey(), collectibleMaxPrice(provider.id)]);
  const intent = {
    interface: action.interface,
    implementation: caret(provider.implementation),
    inputs: {
      owner: wallet.vault,
      asset: asset.address,
      name: slots.name.trim(),
      uri: `${location.origin}/metadata/collectible.json`,
      maxPrice: maxPrice.toString(),
    },
  };

  return { intent, newKeys: [asset], outputs: { sol: SOL_MINT } };
}

/// A trade on a coin's Pump.fun curve. Its minimum comes from the curve's live reserves.
async function swapIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<IntentRequest | null> {
  const provider = providerOf(action, slots, wallet);
  const implementation = provider === undefined ? "" : caret(provider.implementation);

  if (provider?.id === "pumpFunBuy") {
    const coin = coinOf(wallet, slots.toToken);
    if (coin === undefined) return null;

    const lamports = units(slots.amount, SOL_DECIMALS);
    const minOut = await curveBuyMinimum(coin.mint, lamports);
    const inputs = {
      owner: wallet.vault,
      sell: SOL_MINT,
      buy: coin.mint,
      amount: lamports.toString(),
      minOut: minOut.toString(),
    };

    return { interface: action.interface, implementation, inputs };
  }

  if (provider?.id === "pumpFunSell") {
    const coin = coinOf(wallet, slots.token);
    if (coin === undefined) return null;

    const tokens = units(slots.amount, COIN_DECIMALS);
    const minOut = await curveSellMinimum(coin.mint, tokens);
    const inputs = {
      owner: wallet.vault,
      sell: coin.mint,
      buy: SOL_MINT,
      amount: tokens.toString(),
      minOut: minOut.toString(),
    };

    return { interface: action.interface, implementation, inputs };
  }

  return provider?.id === "orca" ? orcaIntent(action, slots, wallet) : null;
}

/// A swap in an Orca Whirlpool. A SOL side uses the implementation that wraps or unwraps SOL in the
/// same transaction, so the vault needs no wrapped SOL.
async function orcaIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<IntentRequest | null> {
  const pool = poolFor(slots.token, slots.toToken);
  const selling = wallet.holdings.find((holding) => holding.symbol === slots.token);
  const buying = isKnown(slots.toToken) ? TOKENS[slots.toToken] : undefined;
  if (pool === undefined || selling === undefined || buying === undefined) return null;

  const variant = slots.token === "SOL" ? ".fromSol" : slots.toToken === "SOL" ? ".toSol" : "";
  const amount = units(slots.amount, selling.decimals);
  const minOut = await whirlpoolMinimum(pool.address, pool.pair[0] === slots.token, amount);
  const inputs = {
    owner: wallet.vault,
    sell: selling.mint,
    buy: buying.mint,
    amount: amount.toString(),
    minOut: minOut.toString(),
    pool: pool.address,
  };

  return {
    interface: action.interface,
    implementation: `chewing.glass/orca.whirlpools.swap${variant}@^1`,
    inputs,
  };
}

/// A deposit into a Kamino Lend reserve. A SOL deposit uses the implementation that wraps it.
async function depositIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<PlannedIntent | null> {
  const reserve = reserveFor(slots.token);
  const holding = wallet.holdings.find((candidate) => candidate.symbol === slots.token);
  if (reserve === undefined || holding === undefined) return null;

  const amount = units(slots.amount, holding.decimals);
  const minShares = await reserveDepositMinimum(reserve.reserve, amount);
  const sol = slots.token === "SOL" ? ".sol" : "";
  const inputs = {
    owner: wallet.vault,
    vault: reserve.reserve,
    asset: holding.mint,
    amount: amount.toString(),
    minShares: minShares.toString(),
  };

  const intent = {
    interface: action.interface,
    implementation: `chewing.glass/kamino.lend.vault.deposit${sol}@^1`,
    inputs,
  };

  return { intent, newKeys: [], outputs: { shareMint: reserve.collateralMint } };
}

/// A withdrawal from a Kamino Lend reserve, burning at most the collateral the vault holds.
async function withdrawIntent(
  action: Action,
  slots: Slots,
  wallet: WalletState
): Promise<PlannedIntent | null> {
  const reserve = reserveFor(slots.token);
  const position = wallet.earn.find((candidate) => candidate.asset === slots.token);
  if (reserve === undefined || position === undefined) return null;

  const amount = units(slots.amount, TOKENS[reserve.asset].decimals);
  const { shares, minAmount } = await reserveRedemption(reserve.reserve, amount, position.shares);
  const sol = slots.token === "SOL" ? ".sol" : "";
  const inputs = {
    owner: wallet.vault,
    vault: reserve.reserve,
    asset: TOKENS[reserve.asset].mint,
    shares: shares.toString(),
    minAmount: minAmount.toString(),
  };

  const intent = {
    interface: action.interface,
    implementation: `chewing.glass/kamino.lend.vault.withdraw${sol}@^1`,
    inputs,
  };

  return { intent, newKeys: [], outputs: { shareMint: reserve.collateralMint } };
}

/// A label in the vault's own book. The bunker prints only this book's labels in a text.
function contactIntent(action: Action, slots: Slots, wallet: WalletState): IntentRequest {
  return {
    interface: action.interface,
    implementation: "chewing.glass/sdp.labels.add@^1",
    inputs: {
      owner: wallet.vault,
      addresses: [slots.recipient],
      labels: [slots.label.trim()],
      kinds: ["wallet"],
    },
  };
}

function sendIntent(action: Action, slots: Slots, wallet: WalletState): IntentRequest | null {
  const holding = wallet.holdings.find((candidate) => candidate.symbol === slots.token);
  if (holding === undefined) return null;

  return {
    interface: action.interface,
    inputs: {
      from: wallet.vault,
      to: contact(slots.recipient, wallet)?.address ?? slots.recipient,
      mint: holding.mint,
      amount: baseUnits(slots.amount, holding.decimals),
      memo: optionalText(slots.values.memo),
    },
  };
}

/// An optional text option: empty or "none" leaves it out.
function optionalText(stated: string | undefined): string | null {
  return stated === undefined || stated === "" || stated.toLowerCase() === "none" ? null : stated;
}

function unstakeIntent(action: Action, slots: Slots, wallet: WalletState): IntentRequest | null {
  const stake = stakeOf(wallet, slots);
  if (stake === undefined) return null;

  return {
    interface: action.interface,
    implementation: "chewing.glass/stakeProgram.deactivate@^1",
    inputs: { owner: wallet.vault, stakeAccount: stake.account },
  };
}

/// The intent for complete slots, or `null` when the action does not run on devnet yet.
export async function intentFor(
  action: Action,
  slots: Slots,
  wallet: WalletState,
  payer: FeePayer
): Promise<PlannedIntent | null> {
  const plain = (intent: IntentRequest | null) =>
    intent === null ? null : { intent, newKeys: [], outputs: {} };

  switch (action.id) {
    case "generic": {
      const generic = await genericIntent(action, slots, wallet);
      return { ...generic, outputs: {} };
    }
    case "send":
      return plain(sendIntent(action, slots, wallet));
    case "stake":
      return plain(await stakeIntent(slots, wallet, action, payer));
    case "swap":
      return plain(await swapIntent(action, slots, wallet));
    case "deposit":
      return depositIntent(action, slots, wallet);
    case "withdraw":
      return withdrawIntent(action, slots, wallet);
    case "unstake":
      return plain(unstakeIntent(action, slots, wallet));
    case "contact":
      return plain(contactIntent(action, slots, wallet));
    case "launch":
      return launchIntent(action, slots, wallet);
    case "mint":
      return mintIntent(action, slots, wallet);
    case "createToken":
      return createTokenIntent(action, slots, wallet);
    case "mintToken":
      return plain(mintTokenIntent(action, slots, wallet));
    case "propose":
      return plain(await proposeIntent(action, slots, wallet));
    case "addMember":
      return plain(await addMemberIntent(action, slots, wallet));
    case "approve":
    case "execute":
      return plain(voteIntent(action, slots, wallet));
    default:
      return null;
  }
}
