import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";

vi.mock("@/lib/config", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/config")>()),
  API_BASE_URL: "http://api.test",
}));

import { ReportProfileModal } from "./report-profile-modal";

function jsonResponse(status: number, body: unknown = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function submitReport() {
  fireEvent.click(screen.getByRole("button", { name: "Report Alice's profile" }));
  fireEvent.click(screen.getByRole("radio", { name: "Spam" }));
  fireEvent.click(screen.getByRole("button", { name: "Submit report" }));
}

// #1645: the report goes through apiFetch like every other write action.
describe("ReportProfileModal submission", () => {
  const fetchMock = vi.fn();

  beforeEach(() => {
    fetchMock.mockReset();
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("sends the auth cookie with the report request", async () => {
    fetchMock.mockResolvedValue(jsonResponse(201));
    render(<ReportProfileModal username="alice" displayName="Alice" />);

    submitReport();

    await waitFor(() => expect(screen.getByText("Report submitted")).toBeInTheDocument());
    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(String(url)).toBe("http://api.test/v1/profiles/alice/report");
    expect(init.method).toBe("POST");
    expect(init.credentials).toBe("include");
    expect(new Headers(init.headers).get("Content-Type")).toBe("application/json");
    expect(JSON.parse(init.body)).toEqual({ reason: "spam" });
  });

  it("hands an expired session to the shared auth-expired flow", async () => {
    fetchMock.mockResolvedValue(jsonResponse(401, { error: "Unauthorized" }));
    const onExpired = vi.fn();
    window.addEventListener("auth:expired", onExpired);
    render(<ReportProfileModal username="alice" displayName="Alice" />);

    submitReport();

    await waitFor(() => expect(onExpired).toHaveBeenCalledTimes(1));
    expect(screen.getByRole("alert")).toHaveTextContent(/session has expired/i);
    // The form stays open so the report can be resubmitted after re-auth.
    expect(screen.getByRole("button", { name: "Submit report" })).toBeInTheDocument();
    window.removeEventListener("auth:expired", onExpired);
  });

  it("keeps the rate-limit message for repeated reports", async () => {
    fetchMock.mockResolvedValue(jsonResponse(429));
    render(<ReportProfileModal username="alice" displayName="Alice" />);

    submitReport();

    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(/already reported this profile/i),
    );
  });
});
