import { describe, expect, it, vi, beforeEach } from "vitest";

const { isConnected } = vi.hoisted(() => ({ isConnected: vi.fn() }));
vi.mock("@stellar/freighter-api", () => ({
  isConnected,
  getAddress: vi.fn(),
  isAllowed: vi.fn(),
  setAllowed: vi.fn(),
  signTransaction: vi.fn(),
}));

import {
  __resetWalletDetectionForTests,
  detectAvailableWallets,
  getAvailableWallets,
  getWalletAdapter,
} from "./wallet-adapters";

describe("Lobstr adapter", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    delete (window as any).lobstr;
  });

  it("passes the network passphrase to signTransaction", async () => {
    const signTransaction = vi.fn().mockResolvedValue({
      signedTxXdr: "signed-xdr",
    });
    (window as any).lobstr = { signTransaction };

    const adapter = getWalletAdapter("lobstr");
    const result = await adapter?.signTransaction("unsigned-xdr", {
      address: "GADDRESS",
      networkPassphrase: "Public Global Stellar Network ; September 2015",
    });

    expect(result).toBe("signed-xdr");
    expect(signTransaction).toHaveBeenCalledWith("unsigned-xdr", {
      networkPassphrase: "Public Global Stellar Network ; September 2015",
    });
  });
});

// #1647: Freighter availability must use the same freighter-api channel that
// connect() relies on, not only window.freighter.
describe("Freighter detection", () => {
  beforeEach(() => {
    isConnected.mockReset();
    __resetWalletDetectionForTests();
    delete (window as any).freighter;
    delete (window as any).albedo;
    delete (window as any).lobstr;
  });

  it("lists Freighter when freighter-api reports it without window.freighter", async () => {
    isConnected.mockResolvedValue({ isConnected: true });

    const wallets = await detectAvailableWallets();

    expect(wallets.map((w) => w.id)).toEqual(["freighter"]);
    // The positive detection is remembered by the synchronous check too.
    expect(getWalletAdapter("freighter")?.isAvailable()).toBe(true);
    expect(getAvailableWallets().map((w) => w.id)).toEqual(["freighter"]);
  });

  it("omits Freighter when the extension is not installed", async () => {
    isConnected.mockResolvedValue({ isConnected: false });

    expect(await detectAvailableWallets()).toEqual([]);
    expect(getWalletAdapter("freighter")?.isAvailable()).toBe(false);
  });

  it("falls back to window.freighter when freighter-api fails", async () => {
    isConnected.mockRejectedValue(new Error("messaging unavailable"));
    (window as any).freighter = true;

    const wallets = await detectAvailableWallets();
    expect(wallets.map((w) => w.id)).toEqual(["freighter"]);
  });

  it("still detects other wallets through their globals", async () => {
    isConnected.mockResolvedValue({ isConnected: false });
    (window as any).albedo = {};
    (window as any).lobstr = {};

    const wallets = await detectAvailableWallets();
    expect(wallets.map((w) => w.id)).toEqual(["albedo", "lobstr"]);
  });
});
