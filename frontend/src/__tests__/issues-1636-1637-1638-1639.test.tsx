import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { NotificationPreferences } from "@/components/notification-preferences";
import SettingsPage from "@/app/settings/page";

const mockPush = vi.fn();
const mockRouter = { push: mockPush };
const mockApiFetch = vi.fn();

vi.mock("next/navigation", () => ({
  useRouter: () => mockRouter,
}));

vi.mock("@/lib/api-client", () => ({
  apiFetch: (...args: unknown[]) => mockApiFetch(...args),
}));

vi.mock("@/components/app-shell", () => ({
  AppShell: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));

vi.mock("@/components/toast", () => ({
  Toast: ({ message }: { message: string }) => <div role="alert">{message}</div>,
}));

describe("NovaSupport issues #1636, #1637, #1638", () => {
  beforeEach(() => {
    mockPush.mockReset();
    mockApiFetch.mockReset();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("#1636: NotificationPreferences surfaces error on non-OK HTTP response", async () => {
    mockApiFetch
      .mockResolvedValueOnce(new Response("Server error", { status: 500 }))
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ emailVerified: true }), { status: 200 }),
      );

    render(<NotificationPreferences username="alice" />);

    await waitFor(() => {
      expect(
        screen.getByText("Failed to load notification preferences"),
      ).toBeInTheDocument();
    });
  });

  it("#1638: NotificationPreferences disables the switch while saving and re-enables only after completion", async () => {
    let resolvePatch!: (res: Response) => void;

    mockApiFetch
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            notifyOnSupport: true,
            notifyOnMilestone: true,
            weeklyDigest: false,
          }),
          { status: 200 },
        ),
      )
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ emailVerified: true }), { status: 200 }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<Response>((res) => {
            resolvePatch = res;
          }),
      );

    render(<NotificationPreferences username="alice" />);

    const toggle = await screen.findByRole("switch", {
      name: "New support received",
    });

    fireEvent.click(toggle);
    expect(toggle).toBeDisabled();
    expect(toggle).toHaveAttribute("aria-checked", "false");

    // Attempting a second click while disabled does not trigger another PATCH
    fireEvent.click(toggle);
    expect(mockApiFetch).toHaveBeenCalledTimes(3);

    resolvePatch(new Response(JSON.stringify({ ok: true }), { status: 200 }));
    await waitFor(() => {
      expect(toggle).not.toBeDisabled();
      expect(toggle).toHaveAttribute("aria-checked", "false");
    });
  });

  it("#1637: SettingsPage distinguishes failed profile fetch from unverified email", async () => {
    mockApiFetch.mockImplementation(async (url: string) => {
      if (url.endsWith("/auth/me")) {
        return new Response(JSON.stringify({ username: "alice" }), { status: 200 });
      }
      if (url.endsWith("/profiles/alice")) {
        return new Response("Internal error", { status: 500 });
      }
      if (url.endsWith("/notification-preferences")) {
        return new Response(
          JSON.stringify({
            notifyOnSupport: true,
            notifyOnMilestone: true,
            weeklyDigest: false,
          }),
          { status: 200 },
        );
      }
      return new Response("Not found", { status: 404 });
    });

    render(<SettingsPage />);

    await waitFor(() => {
      expect(
        screen.getByText("Unable to check verification status"),
      ).toBeInTheDocument();
    });
    expect(screen.queryByText("Not verified")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Resend verification email" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByText("Failed to load email verification status"),
    ).toBeInTheDocument();
  });
});
