// The @solana/web3.js wrapper of LiteSVM 0.8.0 (MIT, https://github.com/LiteSVM/litesvm),
// vendored unchanged except that it loads the native bindings of LiteSVM 1.6.5
// (./native.js). LiteSVM 1.x moved its wrapper to @solana/kit types; its native
// bindings kept the 0.8 interface, and only 1.x loads SBPF v3 programs, the
// only version mainnet deploys. Two changes: setSlotHashes passes plain
// { slot, hash } objects, the input 1.x expects, and a rent epoch of
// u64::MAX survives the round trip through a JavaScript number.
"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.LiteSVM = exports.SimulatedTransactionInfo = exports.TransactionReturnData = exports.TransactionMetadata = exports.StakeHistoryEntry = exports.StakeHistory = exports.SlotHistory = exports.SlotHash = exports.Rent = exports.InnerInstruction = exports.FeatureSet = exports.FailedTransactionMetadata = exports.EpochSchedule = exports.EpochRewards = exports.ComputeBudget = exports.Clock = exports.Account = void 0;
const internal_1 = require("./native.js");
var internal_2 = require("./native.js");
Object.defineProperty(exports, "Account", { enumerable: true, get: function () { return internal_2.Account; } });
Object.defineProperty(exports, "Clock", { enumerable: true, get: function () { return internal_2.Clock; } });
Object.defineProperty(exports, "ComputeBudget", { enumerable: true, get: function () { return internal_2.ComputeBudget; } });
Object.defineProperty(exports, "EpochRewards", { enumerable: true, get: function () { return internal_2.EpochRewards; } });
Object.defineProperty(exports, "EpochSchedule", { enumerable: true, get: function () { return internal_2.EpochSchedule; } });
Object.defineProperty(exports, "FailedTransactionMetadata", { enumerable: true, get: function () { return internal_2.FailedTransactionMetadata; } });
Object.defineProperty(exports, "FeatureSet", { enumerable: true, get: function () { return internal_2.FeatureSet; } });
Object.defineProperty(exports, "InnerInstruction", { enumerable: true, get: function () { return internal_2.InnerInstruction; } });
Object.defineProperty(exports, "Rent", { enumerable: true, get: function () { return internal_2.Rent; } });
Object.defineProperty(exports, "SlotHash", { enumerable: true, get: function () { return internal_2.SlotHash; } });
Object.defineProperty(exports, "SlotHistory", { enumerable: true, get: function () { return internal_2.SlotHistory; } });
Object.defineProperty(exports, "StakeHistory", { enumerable: true, get: function () { return internal_2.StakeHistory; } });
Object.defineProperty(exports, "StakeHistoryEntry", { enumerable: true, get: function () { return internal_2.StakeHistoryEntry; } });
Object.defineProperty(exports, "TransactionMetadata", { enumerable: true, get: function () { return internal_2.TransactionMetadata; } });
Object.defineProperty(exports, "TransactionReturnData", { enumerable: true, get: function () { return internal_2.TransactionReturnData; } });
const web3_js_1 = require("@solana/web3.js");
function toAccountInfo(acc) {
    const owner = new web3_js_1.PublicKey(acc.owner());
    return {
        executable: acc.executable(),
        owner,
        lamports: Number(acc.lamports()),
        data: acc.data(),
        rentEpoch: Number(acc.rentEpoch()),
    };
}
const U64_MAX = 18446744073709551615n;
function fromAccountInfo(acc) {
    const maybeRentEpoch = acc.rentEpoch;
    const rentEpoch = maybeRentEpoch || 0;
    // Number(u64::MAX), the rent-exempt epoch agave 4 gives new accounts,
    // rounds up to 2^64; map it back to u64::MAX.
    const exactRentEpoch = BigInt(rentEpoch) > U64_MAX ? U64_MAX : BigInt(rentEpoch);
    return new internal_1.Account(BigInt(acc.lamports), acc.data, acc.owner.toBytes(), acc.executable, exactRentEpoch);
}
function convertAddressAndAccount(val) {
    return [new web3_js_1.PublicKey(val.address), val.account()];
}
class SimulatedTransactionInfo {
    constructor(inner) {
        this.inner = inner;
    }
    meta() {
        return this.inner.meta();
    }
    postAccounts() {
        return this.inner.postAccounts().map(convertAddressAndAccount);
    }
}
exports.SimulatedTransactionInfo = SimulatedTransactionInfo;
/**
 * The main class in the litesvm library.
 *
 * Use this to send transactions, query accounts and configure the runtime.
 */
class LiteSVM {
    /** Create a new LiteSVM instance with standard functionality enabled */
    constructor() {
        const inner = new internal_1.LiteSvm();
        this.inner = inner;
    }
    /** Create a new LiteSVM instance with minimal functionality enabled */
    static default() {
        const svm = new LiteSVM();
        const inner = internal_1.LiteSvm.default();
        svm.inner = inner;
        return svm;
    }
    /**
     * Set the compute budget
     * @param budget - The new compute budget
     * @returns The modified LiteSVM instance
     */
    withComputeBudget(budget) {
        this.inner.setComputeBudget(budget);
        return this;
    }
    /**
     * Enable or disable sigverify
     * @param sigverify - if false, transaction signatures will not be checked.
     * @returns The modified LiteSVM instance
     */
    withSigverify(sigverify) {
        this.inner.setSigverify(sigverify);
        return this;
    }
    /**
     * Enables or disables transaction blockhash checking.
     * @param check - If false, the blockhash check will be skipped
     * @returns The modified LiteSVM instance
     */
    withBlockhashCheck(check) {
        this.inner.setBlockhashCheck(check);
        return this;
    }
    /**
     * Sets up the standard sysvars.
     * @returns The modified LiteSVM instance
     */
    withSysvars() {
        this.inner.setSysvars();
        return this;
    }
    /**
     * Set the FeatureSet used by the VM instance.
     * @param featureSet The FeatureSet to use.
     * @returns The modified LiteSVM instance
     */
    withFeatureSet(featureSet) {
        this.inner.setFeatureSet(featureSet);
        return this;
    }
    /**
     * Adds the standard builtin programs. Use `withFeatureSet` beforehand to change change what builtins are added.
     * @returns The modified LiteSVM instance
     */
    withBuiltins() {
        this.inner.setBuiltins();
        return this;
    }
    /**
     * Changes the initial lamports in LiteSVM's airdrop account.
     * @param lamports - The number of lamports to set in the airdrop account
     * @returns The modified LiteSVM instance
     */
    withLamports(lamports) {
        this.inner.setLamports(lamports);
        return this;
    }
    /**
     * Adds the standard SPL programs.
     * @returns The modified LiteSVM instance
     */
    withDefaultPrograms() {
        this.inner.setDefaultPrograms();
        return this;
    }
    /**
     * Adds the native mint accounts for SPL Token and Token-2022, if the programs are loaded.
     * @returns The modified LiteSVM instance
     */
    withNativeMints() {
        this.inner.withNativeMints();
        return this;
    }
    /**
     * Changes the capacity of the transaction history.
     * @param capacity - How many transactions to store in history.
     * Set this to 0 to disable transaction history and allow duplicate transactions.
     * @returns The modified LiteSVM instance
     */
    withTransactionHistory(capacity) {
        this.inner.setTransactionHistory(capacity);
        return this;
    }
    /**
     * Set a limit for transaction logs, beyond which they will be truncated.
     * @param limit - The limit in bytes. If null, no limit is enforced.
     * @returns The modified LiteSVM instance
     */
    withLogBytesLimit(limit) {
        this.inner.setLogBytesLimit(limit);
        return this;
    }
    /**
     * Adds the standard precompiles. Use `withFeatureSet` beforehand to change change what builtins are added.
     * @returns The modified LiteSVM instance
     */
    withPrecompiles() {
        this.inner.setPrecompiles();
        return this;
    }
    /**
     * Calculates the minimum balance required to make an account with specified data length rent exempt.
     * @param dataLen - The number of bytes in the account.
     * @returns The required balance in lamports
     */
    minimumBalanceForRentExemption(dataLen) {
        return this.inner.minimumBalanceForRentExemption(dataLen);
    }
    /**
     * Return the account at the given address.
     * If the account is not found, None is returned.
     * @param address - The account address to look up.
     * @returns The account object, if the account exists.
     */
    getAccount(address) {
        const inner = this.inner.getAccount(address.toBytes());
        return inner === null ? null : toAccountInfo(inner);
    }
    /**
     * Create or overwrite an account, subverting normal runtime checks.
     *
     * This method exists to make it easier to set up artificial situations
     * that would be difficult to replicate by sending individual transactions.
     * Beware that it can be used to create states that would not be reachable
     * by sending transactions!
     *
     * @param address - The address to write to.
     * @param account - The account object to write.
     */
    setAccount(address, account) {
        this.inner.setAccount(address.toBytes(), fromAccountInfo(account));
    }
    /**
     * Gets the balance of the provided account address.
     * @param address - The account address.
     * @returns The account's balance in lamports.
     */
    getBalance(address) {
        return this.inner.getBalance(address.toBytes());
    }
    /**
     * Gets the latest blockhash.
     * Since LiteSVM doesn't have blocks, this is an arbitrary value controlled by LiteSVM
     * @returns The designated latest blockhash.
     */
    latestBlockhash() {
        return this.inner.latestBlockhash();
    }
    /**
     * Gets a transaction from the transaction history.
     * @param signature - The transaction signature bytes
     * @returns The transaction, if it is found in the history.
     */
    getTransaction(signature) {
        return this.inner.getTransaction(signature);
    }
    /**
     * Airdrops the lamport amount specified to the given address.
     * @param address The airdrop recipient.
     * @param lamports - The amount to airdrop.
     * @returns The transaction result.
     */
    airdrop(address, lamports) {
        return this.inner.airdrop(address.toBytes(), lamports);
    }
    /**
     * Adds an SBF program to the test environment from the file specified.
     * @param programId - The program ID.
     * @param path - The path to the .so file.
     */
    addProgramFromFile(programId, path) {
        return this.inner.addProgramFromFile(programId.toBytes(), path);
    }
    /**
     * Adds am SBF program to the test environment.
     * @param programId - The program ID.
     * @param programBytes - The raw bytes of the compiled program.
     */
    addProgram(programId, programBytes) {
        return this.inner.addProgram(programId.toBytes(), programBytes);
    }
    /**
     * Adds an SBF program with a specific loader.
     * @param programId - The program ID.
     * @param programBytes - The raw bytes of the compiled program.
     * @param loaderId - The loader program ID.
     */
    addProgramWithLoader(programId, programBytes, loaderId) {
        return this.inner.addProgramWithLoader(programId.toBytes(), programBytes, loaderId.toBytes());
    }
    /**
     * Processes a transaction and returns the result.
     * @param tx - The transaction to send.
     * @returns TransactionMetadata if the transaction succeeds, else FailedTransactionMetadata
     */
    sendTransaction(tx) {
        const internal = this.inner;
        const serialized = tx.serialize({
            requireAllSignatures: true,
            verifySignatures: internal.getSigverify(),
        });
        if (tx instanceof web3_js_1.Transaction) {
            return internal.sendLegacyTransaction(serialized);
        }
        else {
            return internal.sendVersionedTransaction(serialized);
        }
    }
    /**
     * Simulates a transaction
     * @param tx The transaction to simulate
     * @returns SimulatedTransactionInfo if simulation succeeds, else FailedTransactionMetadata
     */
    simulateTransaction(tx) {
        const internal = this.inner;
        const serialized = tx.serialize({
            requireAllSignatures: true,
            verifySignatures: internal.getSigverify(),
        });
        const inner = tx instanceof web3_js_1.Transaction
            ? internal.simulateLegacyTransaction(serialized)
            : internal.simulateVersionedTransaction(serialized);
        return inner instanceof internal_1.FailedTransactionMetadata
            ? inner
            : new SimulatedTransactionInfo(inner);
    }
    /**
     * Expires the current blockhash.
     * The return value of `latestBlockhash()` will be different after calling this.
     */
    expireBlockhash() {
        this.inner.expireBlockhash();
    }
    /**
     * Warps the clock to the specified slot. This is a convenience wrapper
     * around `setClock()`.
     * @param slot - The new slot.
     */
    warpToSlot(slot) {
        this.inner.warpToSlot(slot);
    }
    /**
     * Get the cluster clock.
     * @returns the clock object.
     */
    getClock() {
        return this.inner.getClock();
    }
    /**
     * Overwrite the clock sysvar.
     * @param clock - The clock object.
     */
    setClock(clock) {
        this.inner.setClock(clock);
    }
    /**
     * Get the EpochRewards sysvar.
     * @returns the EpochRewards object.
     */
    getEpochRewards() {
        return this.inner.getEpochRewards();
    }
    /**
     * Overwrite the EpochRewards sysvar.
     * @param rewards - The EpochRewards object.
     */
    setEpochRewards(rewards) {
        this.inner.setEpochRewards(rewards);
    }
    /**
     * Get the EpochSchedule sysvar.
     * @returns the EpochSchedule object.
     */
    getEpochSchedule() {
        return this.inner.getEpochSchedule();
    }
    /**
     * Overwrite the EpochSchedule sysvar.
     * @param schedule - The EpochSchedule object.
     */
    setEpochSchedule(schedule) {
        this.inner.setEpochSchedule(schedule);
    }
    /**
     * Get the last restart slot sysvar.
     * @returns the last restart slot.
     */
    getLastRestartSlot() {
        return this.inner.getLastRestartSlot();
    }
    /**
     * Overwrite the last restart slot sysvar.
     * @param slot - The last restart slot.
     */
    setLastRestartSlot(slot) {
        this.inner.setLastRestartSlot(slot);
    }
    /**
     * Get the cluster rent.
     * @returns The rent object.
     */
    getRent() {
        return this.inner.getRent();
    }
    /**
     * Overwrite the rent sysvar.
     * @param rent - The new rent object.
     */
    setRent(rent) {
        this.inner.setRent(rent);
    }
    /**
     * Get the SlotHashes sysvar.
     * @returns The SlotHash array.
     */
    getSlotHashes() {
        return this.inner.getSlotHashes();
    }
    /**
     * Overwrite the SlotHashes sysvar.
     * @param hashes - The SlotHash array.
     */
    setSlotHashes(hashes) {
        this.inner.setSlotHashes(hashes.map((entry) => ({ slot: entry.slot, hash: entry.hash })));
    }
    /**
     * Get the SlotHistory sysvar.
     * @returns The SlotHistory object.
     */
    getSlotHistory() {
        return this.inner.getSlotHistory();
    }
    /**
     * Overwrite the SlotHistory sysvar.
     * @param history - The SlotHistory object
     */
    setSlotHistory(history) {
        this.inner.setSlotHistory(history);
    }
    /**
     * Get the StakeHistory sysvar.
     * @returns The StakeHistory object.
     */
    getStakeHistory() {
        return this.inner.getStakeHistory();
    }
    /**
     * Overwrite the StakeHistory sysvar.
     * @param history - The StakeHistory object
     */
    setStakeHistory(history) {
        this.inner.setStakeHistory(history);
    }
}
exports.LiteSVM = LiteSVM;
