import React from "react";
import { describe, it, expect, vi, afterEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import "@testing-library/jest-dom";
import { RSSFeedButton } from "../rss-feed-button";

describe("RSSFeedButton", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("shows success when the Clipboard API works", async () => {
    Object.assign(navigator, {
      clipboard: { writeText: vi.fn().mockResolvedValue(undefined) },
    });
    render(<RSSFeedButton username="alice" />);
    fireEvent.click(screen.getByRole("button", { name: /copy rss feed url/i }));
    await waitFor(() =>
      expect(screen.getByRole("status")).toHaveTextContent("RSS feed URL copied"),
    );
  });

  it("shows an error when both the Clipboard API and execCommand fail", async () => {
    Object.assign(navigator, {
      clipboard: { writeText: vi.fn().mockRejectedValue(new Error("denied")) },
    });
    document.execCommand = vi.fn().mockReturnValue(false);
    render(<RSSFeedButton username="alice" />);
    fireEvent.click(screen.getByRole("button", { name: /copy rss feed url/i }));
    await waitFor(() =>
      expect(screen.getByRole("status")).toHaveTextContent(/couldn.t copy/i),
    );
    expect(screen.queryByText("RSS feed URL copied")).not.toBeInTheDocument();
  });
});
