import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent, act } from "@testing-library/react";
import { ThemeToggle } from "./theme-toggle";

type Listener = (event: { matches: boolean }) => void;

// Controllable prefers-color-scheme media query.
function mockSystemTheme(initialDark: boolean) {
  const listeners = new Set<Listener>();
  const media = {
    matches: initialDark,
    media: "(prefers-color-scheme: dark)",
    addEventListener: vi.fn((_: string, l: Listener) => listeners.add(l)),
    removeEventListener: vi.fn((_: string, l: Listener) => listeners.delete(l)),
    addListener: vi.fn(),
    removeListener: vi.fn(),
  };
  vi.stubGlobal("matchMedia", vi.fn(() => media));
  window.matchMedia = globalThis.matchMedia as typeof window.matchMedia;
  return {
    media,
    setDark(dark: boolean) {
      media.matches = dark;
      act(() => listeners.forEach((l) => l({ matches: dark })));
    },
    listenerCount: () => listeners.size,
  };
}

function fireStorage(key: string | null) {
  act(() => {
    window.dispatchEvent(new StorageEvent("storage", { key }));
  });
}

const isDark = () => document.documentElement.classList.contains("dark");
const toggleButton = () => screen.getByRole("button", { name: /Switch to (dark|light) mode/ });

// #1646: live OS theme changes and cross-tab sync.
describe("ThemeToggle", () => {
  beforeEach(() => {
    localStorage.clear();
    document.documentElement.classList.remove("dark");
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("follows live OS theme changes when no theme was chosen", () => {
    const system = mockSystemTheme(false);
    render(<ThemeToggle />);
    expect(isDark()).toBe(false);

    system.setDark(true);
    expect(isDark()).toBe(true);
    expect(toggleButton()).toHaveAccessibleName("Switch to light mode");

    system.setDark(false);
    expect(isDark()).toBe(false);
  });

  it("ignores OS changes once the user picked a theme", () => {
    const system = mockSystemTheme(false);
    render(<ThemeToggle />);

    fireEvent.click(toggleButton()); // explicit choice: dark
    expect(localStorage.getItem("theme")).toBe("dark");

    system.setDark(false);
    expect(isDark()).toBe(true);
  });

  it("applies a theme toggled in another tab", () => {
    mockSystemTheme(false);
    render(<ThemeToggle />);

    localStorage.setItem("theme", "dark");
    fireStorage("theme");
    expect(isDark()).toBe(true);
    expect(toggleButton()).toHaveAccessibleName("Switch to light mode");

    localStorage.setItem("theme", "light");
    fireStorage("theme");
    expect(isDark()).toBe(false);
  });

  it("falls back to the OS theme when another tab clears the choice", () => {
    mockSystemTheme(true);
    localStorage.setItem("theme", "light");
    render(<ThemeToggle />);
    expect(isDark()).toBe(false);

    localStorage.removeItem("theme");
    fireStorage("theme");
    expect(isDark()).toBe(true);
  });

  it("ignores unrelated storage keys", () => {
    mockSystemTheme(false);
    render(<ThemeToggle />);

    localStorage.setItem("theme", "dark");
    fireStorage("walletAddress");
    expect(isDark()).toBe(false);
  });

  it("removes its listeners on unmount", () => {
    const system = mockSystemTheme(false);
    const removeSpy = vi.spyOn(window, "removeEventListener");
    const { unmount } = render(<ThemeToggle />);
    expect(system.listenerCount()).toBe(1);

    unmount();
    expect(system.listenerCount()).toBe(0);
    expect(removeSpy).toHaveBeenCalledWith("storage", expect.any(Function));
    removeSpy.mockRestore();
  });
});
