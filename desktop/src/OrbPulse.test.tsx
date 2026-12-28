// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { OrbPulse } from "./OrbPulse";

let root: ReturnType<typeof createRoot>;
let resize: () => void;
const disconnect = vi.fn();
const motion = Object.assign(new EventTarget(), { matches: false });
let form: DOMRect;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("matchMedia", () => motion);
  vi.stubGlobal("ResizeObserver", class {
    constructor(fn: () => void) { resize = fn; }
    observe() {}
    disconnect = disconnect;
  });
  disconnect.mockClear();
  form = new DOMRect(105, 650, 800, 58);
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    if (this.matches(".glass-orb")) return new DOMRect(365, 100, 280, 280);
    if (this.matches(".command, .command-rim")) return form;
    return new DOMRect(65, 0, 880, 750);
  });
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
  motion.matches = false;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function draw(key = 0) {
  act(() => root.render(<section className="body">
    <div className="welcome"><div className="glass-orb" /></div>
    <form className="command" style={{borderRadius: "16px"}}>
      <span className="command-rim" style={{padding: "2px"}}/>
    </form>
    <OrbPulse key={key} sequence={key} />
  </section>));
  return document.querySelector(".orb-pulse");
}

it("tracks the prompt outline within the workspace through sidebar and height changes", () => {
  const pulse = draw()!;
  expect(pulse.getAttribute("aria-hidden")).toBe("true");
  const rect = pulse.querySelector("rect")!;
  const geometry = () => ["x","y","width","height","rx"].map(key => Number(rect.getAttribute(key)));
  expect(geometry()).toEqual([41,651,798,56,15]);
  expect(pulse.querySelector("path")!.getAttribute("d")).toContain("56 651");
  form = new DOMRect(165, 610, 680, 98);
  act(() => resize());
  expect(geometry()).toEqual([101,611,678,96,15]);
  expect(pulse.querySelector("path")!.getAttribute("d")).toContain("116 611");
  document.querySelector<HTMLElement>(".command")!.style.borderTopLeftRadius = "999px";
  act(() => resize());
  expect(geometry()[4]).toBe(48);
});

it("varies the flight on each click and keeps each route stable through layout checks", () => {
  const random = vi.spyOn(Math, "random").mockReturnValue(.12);
  const path = (svg: Element) => svg.querySelector(".spark path")!.getAttribute("d");
  const first = draw(1)!;
  const firstPath = path(first);
  random.mockReturnValue(.88);
  act(() => resize());
  expect(path(first)).toBe(firstPath);
  const second = draw(2)!;
  expect(path(second)).not.toBe(firstPath);
  for (const layer of second.querySelectorAll("g")) {
    expect(layer.getAttribute("transform")).toBe("translate(880 0) scale(-1 1)");
    expect(layer.querySelector("path")!.getAttribute("d")).toBe(path(second));
  }
  form = new DOMRect(65, 610, 580, 80);
  act(() => resize());
  expect(second.querySelector("g")!.getAttribute("transform")).toBe("translate(580 0) scale(-1 1)");
  expect(path(second)).not.toMatch(/NaN|Infinity/);
  expect(draw(3)!.querySelector("g")!.hasAttribute("transform")).toBe(false);
});

it("replaces each pulse, retires its observers and stops on a motion change", () => {
  draw();
  const pulse = draw(1)!;
  expect(disconnect).toHaveBeenCalledTimes(1);
  expect(document.querySelectorAll(".orb-pulse")).toHaveLength(1);
  motion.matches = true;
  act(() => motion.dispatchEvent(new Event("change")));
  expect(disconnect).toHaveBeenCalledTimes(2);
  expect(pulse.isConnected).toBe(false);
  expect(draw(2)).toBeNull();
});

it("skips the decorative pulse without resize support", () => {
  vi.stubGlobal("ResizeObserver", undefined);
  expect(draw()).toBeNull();
});

it("releases observers at animation end or when the window is hidden", () => {
  const pulse = draw()!;
  act(() => pulse.querySelector("rect")!.dispatchEvent(new Event("animationend", { bubbles: true })));
  expect(pulse.isConnected).toBe(false);
  expect(disconnect).toHaveBeenCalledTimes(1);
  const second = draw(1)!;
  act(() => document.dispatchEvent(new Event("visibilitychange")));
  expect(second.isConnected).toBe(false);
  expect(disconnect).toHaveBeenCalledTimes(2);
});
