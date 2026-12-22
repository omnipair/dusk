import { PublicKey, Connection, Commitment, TransactionConfirmationStrategy, RpcResponseAndContext, SignatureResult, Transaction, Message, VersionedTransaction, Signer, SendOptions, ComputeBudgetProgram } from "@solana/web3.js";
import { ComputeBudget, LiteSVM } from "./litesvm/index.js";
import { recordTransactionComputeUnits } from "./instruction-coverage.js";

const REQUEST_HEAP_FRAME = 1;
const MIN_HEAP_FRAME_BYTES = 32 * 1024;
const MAX_HEAP_FRAME_BYTES = 256 * 1024;

/** The heap frame a transaction requests, when it carries a valid request. */
function requestedHeapFrameBytes(transaction: Transaction | VersionedTransaction): number | undefined {
  const instructions = transaction instanceof VersionedTransaction
    ? transaction.message.compiledInstructions.map((ix) => ({
      programId: transaction.message.staticAccountKeys[ix.programIdIndex],
      data: Buffer.from(ix.data),
    }))
    : transaction.instructions.map((ix) => ({ programId: ix.programId, data: Buffer.from(ix.data) }));
  for (const { programId, data } of instructions) {
    if (!programId.equals(ComputeBudgetProgram.programId) || data.length !== 5 || data[0] !== REQUEST_HEAP_FRAME) continue;
    const bytes = data.readUInt32LE(1);
    return bytes % 1024 === 0 && bytes >= MIN_HEAP_FRAME_BYTES && bytes <= MAX_HEAP_FRAME_BYTES ? bytes : undefined;
  }
  return undefined;
}

/**
 * A pinned compute budget makes LiteSVM ignore every compute-budget
 * instruction. The cluster grants a transaction's requested heap frame, so
 * apply that request to its own execution while keeping the pinned
 * compute-unit limit for every transaction.
 */
export function honorHeapFrameRequests(svm: LiteSVM, budget: ComputeBudget): LiteSVM {
  let current = budget;
  const setBudget = svm.withComputeBudget.bind(svm);
  svm.withComputeBudget = (next: ComputeBudget) => {
    current = next;
    return setBudget(next);
  };
  for (const name of ["sendTransaction", "simulateTransaction"] as const) {
    const execute = (svm[name] as (transaction: Transaction | VersionedTransaction) => unknown).bind(svm);
    (svm as any)[name] = (transaction: Transaction | VersionedTransaction) => {
      const bytes = requestedHeapFrameBytes(transaction);
      if (bytes === undefined) return execute(transaction);
      const pinned = current.heapSize;
      current.heapSize = bytes;
      setBudget(current);
      try {
        return execute(transaction);
      } finally {
        current.heapSize = pinned;
        setBudget(current);
      }
    };
  }
  return svm;
}

export type MeasuredTransaction<T extends Transaction | VersionedTransaction = Transaction> = {
  signature: string;
  transaction: T;
  computeUnits: bigint;
};

// Create a Connection wrapper for LiteSVM that intercepts all calls
export class LiteSVMConnection extends Connection {
  private computeUnitSamples: bigint[] = [];

  constructor(private svm: LiteSVM) {
    // Use a dummy URL - we'll override all methods anyway
    super("http://localhost:8899", "confirmed");
    // Override the internal _rpcRequest to handle RPC calls
    (this as any)._rpcRequest = async (method: string, args: any[]) => {
      // Handle getAccountInfo RPC calls
      if (method === "getAccountInfo") {
        const address = new PublicKey(args[0]);
        const accountInfo = await this.getAccountInfo(address, args[1]);
        return {
          context: { slot: 0 },
          value: accountInfo
        };
      }
      // Handle getBalance RPC calls
      if (method === "getBalance") {
        const address = new PublicKey(args[0]);
        const balance = await this.getBalance(address, args[1]);
        return {
          context: { slot: 0 },
          value: balance
        };
      }
      // Handle getMinimumBalanceForRentExemption
      if (method === "getMinimumBalanceForRentExemption") {
        const dataLength = args[0];
        const minBalance = await this.getMinimumBalanceForRentExemption(dataLength, args[1]);
        return minBalance;
      }
      // Handle getLatestBlockhash
      if (method === "getLatestBlockhash") {
        return await this.getLatestBlockhash(args[0]);
      }
      // Handle other RPC methods that we don't support yet
      throw new Error(`Unsupported RPC method: ${method}. LiteSVM connection does not support HTTP RPC calls.`);
    };
  }

  // Overload signatures to match Connection interface
  async sendTransaction(
    transaction: Transaction,
    signers: Signer[],
    options?: SendOptions
  ): Promise<string>;
  async sendTransaction(
    transaction: VersionedTransaction,
    options?: SendOptions
  ): Promise<string>;
  async sendTransaction(
    transaction: Transaction | VersionedTransaction,
    signersOrOptions?: Signer[] | SendOptions,
    _maybeOptions?: SendOptions
  ): Promise<string> {
    // Handle both overload cases
    let signers: Signer[] | undefined;
    if (Array.isArray(signersOrOptions)) {
      signers = signersOrOptions;
    }
    // Ensure transaction has a recent blockhash
    if (transaction instanceof Transaction) {
      if (!transaction.recentBlockhash) {
        const { blockhash } = await this.getLatestBlockhash();
        transaction.recentBlockhash = blockhash;
      }
      // Sign the transaction if signers are provided
      if (signers) {
        transaction.sign(...signers);
      }
    }
    
    const result = this.svm.sendTransaction(transaction as any);

    // Check if result has err method (FailedTransactionMetadata)
    if (result && typeof (result as any).err === 'function') {
      const err = (result as any).err();
      const meta = (result as any).meta?.();
      const logs = meta?.logs?.() || [];
      const prettyLogs = meta?.prettyLogs?.();
      const errMsg = err
        ? (typeof err === 'string' ? err : err.toString?.() || JSON.stringify(err))
        : (logs.length > 0 ? `Transaction failed. Logs: ${logs.join('\n')}` : "Transaction failed");
      const logMsg = prettyLogs || (logs.length > 0 ? logs.join('\n') : "");
      if (logMsg) {
        throw new Error(`Transaction failed: ${errMsg}\nLogs:\n${logMsg}`);
      }
      throw new Error(`Transaction failed: ${errMsg}`);
    }
    
    // Check if result has err property
    if (result && "err" in result && result.err) {
      const errMsg = typeof result.err === 'string' ? result.err : JSON.stringify(result.err);
      throw new Error(`Transaction failed: ${errMsg}`);
    }

    this.recordComputeUnits(transaction, result);
    
    // Return a dummy signature - we'll use the transaction signature if available
    if (transaction instanceof Transaction && transaction.signature) {
      return Buffer.from(transaction.signature).toString('base64');
    }
    return "signature";
  }

  async sendTransactionMeasured<T extends Transaction | VersionedTransaction>(
    transaction: T,
    signers: Signer[],
    options?: SendOptions
  ): Promise<MeasuredTransaction<T>> {
    const sampleCountBefore = this.computeUnitSamples.length;
    if (transaction instanceof VersionedTransaction && signers.length > 0) transaction.sign(signers);
    const signature = transaction instanceof Transaction
      ? await this.sendTransaction(transaction, signers, options)
      : await this.sendTransaction(transaction, options);
    if (this.computeUnitSamples.length !== sampleCountBefore + 1) {
      throw new Error("LiteSVM did not record exactly one compute sample for the submitted transaction");
    }
    return {
      signature,
      transaction,
      computeUnits: this.computeUnitSamples[sampleCountBefore],
    };
  }

  async sendRawTransaction(raw: Buffer, _options?: any): Promise<string> {
    // Deserialize and send
    try {
      const tx = Transaction.from(raw);
      // Get blockhash if not set
      if (!tx.recentBlockhash) {
        const { blockhash } = await this.getLatestBlockhash();
        tx.recentBlockhash = blockhash;
      }
      // Transaction should already be signed, but verify
      if (!tx.signature) {
        throw new Error("Transaction is not signed");
      }
      const result = this.svm.sendTransaction(tx as any);
      
      // Check if result has err method (FailedTransactionMetadata)
      if (result && typeof (result as any).err === 'function') {
        const err = (result as any).err();
        const meta = (result as any).meta?.();
        const logs = meta?.logs?.() || [];
        const errStr = err ? err.toString() : "Unknown error";
        const logStr = logs.length > 0 ? `\nLogs: ${logs.join('\n')}` : "";
        throw new Error(`Transaction failed: ${errStr}${logStr}`);
      }
      
      // Check if result has err property
      if (result && "err" in result && result.err) {
        const errMsg = typeof result.err === 'string' ? result.err : JSON.stringify(result.err);
        throw new Error(`Transaction failed: ${errMsg}`);
      }

      this.recordComputeUnits(tx, result);
      
      // Check if result has signature method (success case)
      if (result && typeof (result as any).signature === 'function') {
        // Success - return signature
        return Buffer.from((result as any).signature()).toString('base64');
      }
    } catch (e: any) {
      throw new Error(`Failed to send raw transaction: ${e.message || e}`);
    }
  }

  private recordComputeUnits(
    transaction: Transaction | VersionedTransaction,
    result: unknown
  ) {
    const computeUnits =
      result && typeof (result as any).computeUnitsConsumed === "function"
        ? BigInt((result as any).computeUnitsConsumed())
        : undefined;
    if (computeUnits === undefined) {
      return;
    }
    this.computeUnitSamples.push(computeUnits);
    recordTransactionComputeUnits(transaction, computeUnits);
  }

  async getLatestBlockhash(_commitment?: Commitment): Promise<{ blockhash: string; lastValidBlockHeight: number }> {
    return {
      blockhash: this.svm.latestBlockhash(),
      lastValidBlockHeight: 0
    };
  }

  async confirmTransaction(
    _strategy: TransactionConfirmationStrategy | string,
    _commitment?: Commitment
  ): Promise<RpcResponseAndContext<SignatureResult>> {
    // LiteSVM transactions are immediately confirmed
    return { 
      value: { err: null },
      context: { slot: 0 }
    };
  }

  async requestAirdrop(to: PublicKey, lamports: number): Promise<string> {
    const result = this.svm.airdrop(to, BigInt(lamports));
    if (result && "err" in result) {
      throw new Error(`Airdrop failed: ${JSON.stringify(result.err)}`);
    }
    return "signature";
  }

  async getAccountInfo(address: PublicKey, _commitment?: Commitment): Promise<any> {
    const account = this.svm.getAccount(address);
    if (!account) return null;
    
    // account is already AccountInfoBytes (AccountInfo<Uint8Array>)
    // Convert owner bytes to PublicKey
    const owner = new PublicKey(account.owner);
    
    // Ensure data is a Buffer
    const data = Buffer.from(account.data);
    
    // Convert lamports to number if it's a bigint
    const lamports = typeof account.lamports === 'bigint' ? Number(account.lamports) : account.lamports;
    
    return {
      executable: account.executable,
      owner: owner,
      lamports: lamports,
      data: data,
      rentEpoch: 0
    };
  }

  async getAccountInfoAndContext(address: PublicKey, config?: any): Promise<any> {
    return { context: { slot: Number(this.svm.getClock().slot) }, value: await this.getAccountInfo(address, config) };
  }

  async getBalance(address: PublicKey, _commitment?: Commitment): Promise<number> {
    const balance = this.svm.getBalance(address);
    return balance ? Number(balance) : 0;
  }

  async getMinimumBalanceForRentExemption(dataLength: number, _commitment?: Commitment): Promise<number> {
    const minBalance = this.svm.minimumBalanceForRentExemption(BigInt(dataLength));
    return Number(minBalance);
  }

  // Override getProgramAccounts to prevent HTTP calls
  async getProgramAccounts(_programId: PublicKey, _configOrCommitment?: any): Promise<any> {
    return {
      context: { slot: 0 },
      value: []
    };
  }

  // Execute SDK preview RPCs against the actual SVM bank without committing.
  async simulateTransaction(message: Transaction | VersionedTransaction | Message, config?: any): Promise<any> {
    const transaction = message instanceof Message ? Transaction.populate(message) : message;
    const slot = Number(this.svm.getClock().slot);
    if (config?.minContextSlot !== undefined && slot < config.minContextSlot) throw new Error("Minimum context slot not reached");
    if (config?.accounts || config?.innerInstructions) throw new Error("Account/inner-instruction RPC snapshots are not implemented in this adapter");
    if (config?.replaceRecentBlockhash) {
      if (transaction instanceof VersionedTransaction) transaction.message.recentBlockhash = this.svm.latestBlockhash();
      else transaction.recentBlockhash = this.svm.latestBlockhash();
    }
    if (Array.isArray(config) && transaction instanceof Transaction) transaction.sign(...config);
    this.svm.withSigverify(config?.sigVerify !== false);
    try {
      const result = this.svm.simulateTransaction(transaction) as any;
      const meta = result.meta();
      const returned = meta.returnData();
      return { context: { slot }, value: {
        err: typeof result.err === "function" ? result.err().toString() : null,
        logs: meta.logs(), unitsConsumed: Number(meta.computeUnitsConsumed()),
        returnData: returned ? { programId: new PublicKey(returned.programId()).toBase58(),
          data: [Buffer.from(returned.data()).toString("base64"), "base64"] } : null,
      } };
    } finally {
      this.svm.withSigverify(true);
    }
  }
}
