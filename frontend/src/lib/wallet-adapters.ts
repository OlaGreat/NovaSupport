/**
 * Wallet adapter pattern for Stellar wallets.
 * Provides a consistent interface across Freighter, Albedo, and Lobstr.
 */

import { Networks } from "@stellar/stellar-sdk";

export type WalletId = "freighter" | "albedo" | "lobstr";

export type WalletErrorCode =
  | "NOT_FOUND"
  | "CONNECTION_DENIED"
  | "SIGNING_DENIED"
  | "SIGNING_FAILED"
  | "UNKNOWN";

export class WalletError extends Error {
  constructor(
    message: string,
    public code: WalletErrorCode,
  ) {
    super(message);
    this.name = "WalletError";
  }
}

export interface SignTransactionOptions {
  address: string;
  networkPassphrase: string;
}

export interface WalletAdapter {
  id: WalletId;
  name: string;
  icon: string;
  /** Synchronous best-effort check, safe to call during render. */
  isAvailable(): boolean;
  /**
   * Optional authoritative check using the same mechanism `connect()` relies
   * on. Adapters without it are detected through `isAvailable()` alone.
   */
  detect?(): Promise<boolean>;
  connect(): Promise<string>;
  signTransaction(xdr: string, options: SignTransactionOptions): Promise<string>;
}

// ─── Shared error mapping ─────────────────────────────────────────────────────

export function mapWalletError(error: unknown): string {
  if (error instanceof WalletError) {
    switch (error.code) {
      case "SIGNING_DENIED":
        return "You declined the transaction in your wallet.";
      case "NOT_FOUND":
        const baseMessage = error.message.endsWith(".") ? error.message.slice(0, -1) : error.message;
        return `${baseMessage}. Please install a Stellar wallet extension.`;
      case "CONNECTION_DENIED":
        return "Wallet access was not granted. Please allow the site and try again.";
      case "SIGNING_FAILED":
        return error.message || "Your wallet did not return a signed transaction.";
      default:
        return error.message || "An unexpected wallet error occurred.";
    }
  }
  if (error instanceof Error) return error.message;
  return "An unexpected error occurred.";
}

// ─── Freighter ────────────────────────────────────────────────────────────────

// Freighter reports a user decline as an error string. Other errors (network
// mismatch, extension fault) are failures, not declines, and must not be shown
// as "you declined".
const FREIGHTER_DECLINE_PATTERN = /reject|declin|denied|cancel/i;

function isFreighterDecline(message: string): boolean {
  return FREIGHTER_DECLINE_PATTERN.test(message);
}

// #1647: connect() and signTransaction() talk to the extension through
// @stellar/freighter-api's messaging channel, not through `window.freighter`,
// which not every Freighter version injects. Detection therefore asks the same
// API (`isConnected()`), and remembers a positive answer so the synchronous
// isAvailable() agrees with it afterwards.
let freighterDetected = false;

// Load @stellar/freighter-api once and share the module between detection,
// connect() and signTransaction(), so concurrent callers never race separate
// dynamic imports of it. A failed load is not cached, so it can be retried.
let freighterApiPromise: Promise<typeof import("@stellar/freighter-api")> | null = null;

function loadFreighterApi() {
  freighterApiPromise ??= import("@stellar/freighter-api").catch((error) => {
    freighterApiPromise = null;
    throw error;
  });
  return freighterApiPromise;
}

const freighterAdapter: WalletAdapter = {
  id: "freighter",
  name: "Freighter",
  icon: "\u{1F6A2}", // ship
  isAvailable() {
    if (typeof window === "undefined") return false;
    return freighterDetected || !!(window as any).freighter;
  },
  async detect() {
    if (typeof window === "undefined") return false;
    try {
      const api = await loadFreighterApi();
      if (typeof api.isConnected === "function") {
        const result = await api.isConnected();
        if (result?.isConnected) {
          freighterDetected = true;
          return true;
        }
      }
    } catch {
      // Extension messaging unavailable; fall back to the global check.
    }
    return this.isAvailable();
  },
  async connect() {
    const { getAddress, isAllowed, setAllowed } = await loadFreighterApi();
    const access = await isAllowed();
    // #1632: check error field from isAllowed() before treating !isAllowed as permission denied
    if (access.error) {
      throw new WalletError(String(access.error), "UNKNOWN");
    }
    if (!access.isAllowed) {
      const permission = await setAllowed();
      // #1632: check error field from setAllowed() before treating !isAllowed as permission denied
      if (permission.error) {
        throw new WalletError(String(permission.error), "UNKNOWN");
      }
      if (!permission.isAllowed)
        throw new WalletError("Freighter permission denied.", "CONNECTION_DENIED");
    }
    const result = await getAddress();
    if (result.error) {
      const message = String(result.error);
      throw new WalletError(
        message,
        isFreighterDecline(message) ? "CONNECTION_DENIED" : "UNKNOWN",
      );
    }
    return result.address;
  },
  async signTransaction(xdr, { address, networkPassphrase }) {
    const { signTransaction } = await loadFreighterApi();
    const result = await signTransaction(xdr, { address, networkPassphrase });
    if (result.error) {
      const message = String(result.error);
      throw new WalletError(
        message,
        isFreighterDecline(message) ? "SIGNING_DENIED" : "SIGNING_FAILED",
      );
    }
    if (!result.signedTxXdr)
      throw new WalletError("Freighter did not return a signed transaction.", "SIGNING_FAILED");
    return result.signedTxXdr;
  },
};

// ─── Albedo ───────────────────────────────────────────────────────────────────

// #1633: Albedo is a web-based intent service, not a browser extension.
// It requires the @albedo-link/intent npm package for integration.
// window.albedo will never be injected by an extension.
// TODO: Install @albedo-link/intent and implement proper Albedo integration.
const albedoAdapter: WalletAdapter = {
  id: "albedo",
  name: "Albedo",
  icon: "\u2600\uFE0F", // sun
  isAvailable() {
    // #1633: This always returns false because window.albedo is never injected.
    // Proper fix requires installing @albedo-link/intent package.
    if (typeof window === "undefined") return false;
    return !!(window as any).albedo;
  },
  async connect() {
    const albedo = (window as any).albedo;
    if (!albedo) throw new WalletError("Albedo extension not found.", "NOT_FOUND");
    const result = await albedo.publicKey({ require_existing: false });
    if (!result?.pubkey)
      throw new WalletError("Albedo did not return a public key.", "CONNECTION_DENIED");
    return result.pubkey;
  },
  async signTransaction(xdr, { networkPassphrase }) {
    const albedo = (window as any).albedo;
    if (!albedo) throw new WalletError("Albedo extension not found.", "NOT_FOUND");
    // Albedo's tx() expects the shorthand "public" | "testnet", not the full
    // network passphrase. Passing the passphrase makes every sign fail (#707).
    const network =
      networkPassphrase === Networks.PUBLIC ? "public" : "testnet";
    const result = await albedo.tx({ xdr, network });
    if (!result?.signed_envelope_xdr)
      throw new WalletError("Albedo did not return a signed transaction.", "SIGNING_FAILED");
    return result.signed_envelope_xdr;
  },
};

// ─── Lobstr ───────────────────────────────────────────────────────────────────

const lobstrAdapter: WalletAdapter = {
  id: "lobstr",
  name: "Lobstr",
  icon: "\u{1F99E}", // lobster
  isAvailable() {
    if (typeof window === "undefined") return false;
    return !!(window as any).lobstr;
  },
  async connect() {
    const lobstr = (window as any).lobstr;
    if (!lobstr) throw new WalletError("Lobstr extension not found.", "NOT_FOUND");
    const result = await lobstr.getPublicKey();
    if (!result) throw new WalletError("Lobstr did not return a public key.", "CONNECTION_DENIED");
    return result;
  },
  async signTransaction(xdr, { networkPassphrase }) {
    const lobstr = (window as any).lobstr;
    if (!lobstr) throw new WalletError("Lobstr extension not found.", "NOT_FOUND");
    const result = await lobstr.signTransaction(xdr, { networkPassphrase });
    if (!result?.signedTxXdr)
      throw new WalletError("Lobstr did not return a signed transaction.", "SIGNING_FAILED");
    return result.signedTxXdr;
  },
};

// ─── Registry ─────────────────────────────────────────────────────────────────

const ALL_ADAPTERS: WalletAdapter[] = [
  freighterAdapter,
  albedoAdapter,
  lobstrAdapter,
];

/** Synchronous best-effort list, based on each adapter's `isAvailable()`. */
export function getAvailableWallets(): WalletAdapter[] {
  return ALL_ADAPTERS.filter((a) => a.isAvailable());
}

/**
 * Authoritative list: uses each adapter's `detect()` when it has one (for
 * Freighter, the same freighter-api channel `connect()` uses), otherwise
 * `isAvailable()`. Never rejects; a failing check counts as unavailable.
 */
export async function detectAvailableWallets(): Promise<WalletAdapter[]> {
  const results = await Promise.all(
    ALL_ADAPTERS.map(async (adapter) => {
      try {
        return adapter.detect ? await adapter.detect() : adapter.isAvailable();
      } catch {
        return false;
      }
    }),
  );
  return ALL_ADAPTERS.filter((_, i) => results[i]);
}

/** Test-only: forget a cached Freighter detection. */
export function __resetWalletDetectionForTests() {
  freighterDetected = false;
}

export function getWalletAdapter(id: WalletId): WalletAdapter | undefined {
  return ALL_ADAPTERS.find((a) => a.id === id);
}

export function getStoredWalletAddress(): string | null {
  if (typeof window === "undefined" || typeof localStorage === "undefined") {
    return null;
  }
  return localStorage.getItem("walletAddress");
}
