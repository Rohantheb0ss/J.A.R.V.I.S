// @vitest-environment jsdom
import { expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn().mockResolvedValue(undefined));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("./QuickAsk", () => ({ QuickAsk: () => null }));
vi.mock("./App", () => { throw new Error("synthetic module failure"); });

it("keeps a local way to retry or explicitly quit if the main view cannot load", async () => {
  document.body.innerHTML = '<div id="root"></div>';
  await import("./main");
  await vi.waitFor(() => expect(document.body.textContent).toContain("Retry"));
  expect(document.body.textContent).not.toContain("synthetic module failure");
  expect(invoke).not.toHaveBeenCalled();
  const quit = Array.from(document.querySelectorAll("button")).find(b => b.textContent === "Quit");
  expect(quit).toBeDefined();
  quit!.click();
  expect(invoke).toHaveBeenCalledWith("layout", { mode: "quit", pin: false });
});
