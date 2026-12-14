import { base58 } from "@sdp/intents-client/encoding";
import { signerAddresses, unsignedTransaction } from "@sdp/intents-client/transaction-layout";
import { describe, expect, it } from "vitest";

import { type Instruction, v1Message } from "@/devnet/message";
import { SYSTEM_PROGRAM } from "@/tokens";

const PAYER = "Vote111111111111111111111111111111111111111";
const RECIPIENT = "SysvarC1ock11111111111111111111111111111111";
// biome-ignore lint/security/noSecrets: a public test blockhash.
const BLOCKHASH = "4uQeVj5tqViQh7yWWGStvkEG1Zmhx6uasJtWCJziofM";

const transfer: Instruction = {
  program: SYSTEM_PROGRAM,
  accounts: [
    { address: PAYER, signer: true, writable: true },
    { address: RECIPIENT, signer: false, writable: true },
  ],
  data: Uint8Array.from([2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
};

describe("v1Message", () => {
  const message = v1Message(PAYER, [transfer], BLOCKHASH);

  it("starts with the v1 prefix and one required signature", () => {
    expect(message[0]).toBe(0x81);
    expect(message[1]).toBe(1);
  });

  it("sets the compute unit limit and the loaded accounts data size limit", () => {
    const mask = new DataView(message.buffer, message.byteOffset).getUint32(4, true);

    expect(mask & 0b1100).toBe(0b1100);
  });

  it("names the payer as the only signer", () => {
    expect(signerAddresses(message)).toEqual([PAYER]);
  });

  it("places the empty signature after the message", () => {
    const wire = unsignedTransaction(message, []);

    expect(wire.length).toBe(message.length + 64);
    expect([...wire.subarray(0, message.length)]).toEqual([...message]);
  });

  it("places a presigned signature in the slot of its signer", () => {
    const signature = new Uint8Array(64).fill(9);
    const [signer] = signerAddresses(message);
    const wire = unsignedTransaction(message, [
      { address: signer ?? base58(new Uint8Array(32)), signature },
    ]);

    expect([...wire.subarray(message.length)]).toEqual([...signature]);
  });
});
