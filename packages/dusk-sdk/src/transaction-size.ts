import { PACKET_DATA_SIZE, type VersionedMessage } from "@solana/web3.js";

/** A transaction over Solana's packet limit even with the lookup tables it was given. */
export class DuskTransactionSizeError extends Error {
  readonly limit = PACKET_DATA_SIZE;
  constructor(readonly size: number) {
    super(`Transaction is ${size} bytes, over Solana's ${PACKET_DATA_SIZE}-byte limit; `
      + "pass an active address lookup table that holds its accounts");
    this.name = "DuskTransactionSizeError";
  }
}

const shortVecLength = (length: number) => length < 0x80 ? 1 : length < 0x4000 ? 2 : 3;
const list = (length: number) => shortVecLength(length) + length;

/** The bytes a transaction with `message` takes on the wire once signed. It is
 * counted, not serialized: web3.js throws while serializing a message over the
 * limit, before it can report the size. Compare it with `PACKET_DATA_SIZE`. */
export function serializedTransactionSize(message: VersionedMessage): number {
  const signatures = message.header.numRequiredSignatures;
  const keys = message.staticAccountKeys.length;
  const instructions = message.compiledInstructions.reduce((total, instruction) =>
    total + 1 + list(instruction.accountKeyIndexes.length) + list(instruction.data.length), 0);
  const lookups = message.addressTableLookups.reduce((total, lookup) =>
    total + 32 + list(lookup.writableIndexes.length) + list(lookup.readonlyIndexes.length), 0);
  return shortVecLength(signatures) + 64 * signatures
    + (message.version === "legacy" ? 0 : 1 + shortVecLength(message.addressTableLookups.length) + lookups)
    + 3 + shortVecLength(keys) + 32 * keys + 32
    + shortVecLength(message.compiledInstructions.length) + instructions;
}
