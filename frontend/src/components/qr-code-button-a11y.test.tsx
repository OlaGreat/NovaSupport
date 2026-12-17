import { describe, it, expect } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import { QRCodeButton } from "./qr-code-button";

// #1644: the toggle discloses a popup dialog, so it must expose that it opens
// a dialog and whether that dialog is currently open.
describe("QRCodeButton toggle accessibility", () => {
  function toggleOnce(toggle: HTMLElement) {
    fireEvent.mouseDown(toggle);
    fireEvent.click(toggle);
  }

  it("announces that it opens a dialog and starts collapsed", () => {
    render(<QRCodeButton username="alice" />);
    const toggle = screen.getByRole("button", { name: "Show QR code" });

    expect(toggle).toHaveAttribute("aria-haspopup", "dialog");
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).not.toHaveAttribute("aria-controls");
  });

  it("reflects the open state and points at the dialog it controls", () => {
    render(<QRCodeButton username="alice" />);
    const toggle = screen.getByRole("button", { name: "Show QR code" });

    toggleOnce(toggle);
    const dialog = screen.getByRole("dialog");
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    expect(dialog.id).not.toBe("");
    expect(toggle).toHaveAttribute("aria-controls", dialog.id);

    toggleOnce(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(toggle).not.toHaveAttribute("aria-controls");
  });

  it("collapses when the dialog is closed with Escape or its close button", () => {
    render(<QRCodeButton username="alice" />);
    const toggle = screen.getByRole("button", { name: "Show QR code" });

    toggleOnce(toggle);
    fireEvent.keyDown(document, { key: "Escape" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");

    toggleOnce(toggle);
    fireEvent.click(screen.getByRole("button", { name: "Close QR code" }));
    expect(toggle).toHaveAttribute("aria-expanded", "false");
  });
});
