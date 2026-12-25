// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { EffectsPage } from "./ExperimentalEffects";
import { painters } from "./effectPainters";

it("reveals fixed dark-gray letters only around an active pointer", () => {
  const fillText = vi.fn(function (this: CanvasRenderingContext2D, _letter: string, _x: number, _y: number) {
    expect(this.globalAlpha).toBe(1);
  });
  const ctx = { fillText } as unknown as CanvasRenderingContext2D;
  const pointer = { x: 350, y: 300, active: false };
  painters.ascii(ctx, 900, 600, 0, pointer, "", "");
  expect(fillText).not.toHaveBeenCalled();
  pointer.active = true;
  painters.ascii(ctx, 900, 600, 0, pointer, "", "");
  expect(ctx.fillStyle).toBe("#595959");
  expect(fillText.mock.calls.length).toBeGreaterThan(200);
  for (const [letter, x, y] of fillText.mock.calls) {
    expect(letter).toMatch(/^[\p{L}\p{N}\p{Sm}]$/u);
    expect(Math.hypot(x - pointer.x, y - pointer.y)).toBeLessThan(126);
  }
  const first = fillText.mock.calls.slice();
  const visibleGlyphs = first.map(([glyph]) => glyph).join("");
  expect(visibleGlyphs).toMatch(/\p{Script=Greek}/u);
  expect(visibleGlyphs).toMatch(/\p{Script=Cyrillic}/u);
  expect(visibleGlyphs).toMatch(/\p{Script=Katakana}/u);
  expect(visibleGlyphs).toMatch(/\p{Sm}/u);
  const original = new Map(first.map(([letter, x, y]) => [`${x},${y}`, letter]));
  for (const xPosition of [350, 410]) {
    fillText.mockClear();
    pointer.x = xPosition;
    painters.ascii(ctx, 900, 600, 1, pointer, "", "");
    expect(fillText.mock.calls).not.toEqual(first);
    const shared = fillText.mock.calls.filter(([, x, y]) => original.has(`${x},${y}`));
    expect(shared.length).toBeGreaterThan(150);
    for (const [letter, x, y] of shared) {
      expect(original.get(`${x},${y}`)).toBe(letter);
    }
  }
});

it("both painters change their output around the pointer", () => {
  const moveTo = vi.fn();
  const fillText = vi.fn();
  const ctx = {
    beginPath() {},
    lineTo() {},
    stroke() {},
    moveTo,
    fillText,
  } as unknown as CanvasRenderingContext2D;
  for (const [paint, observe] of [
    [painters.rings, moveTo],
    [painters.waves, fillText],
  ] as const) {
    paint(
      ctx,
      320,
      160,
      1,
      { x: 160, y: 80, active: false },
      "#9445ff",
      "#c6ff00",
    );
    const idle = observe.mock.calls.slice();
    observe.mockClear();
    paint(
      ctx,
      320,
      160,
      1,
      { x: 160, y: 80, active: true },
      "#9445ff",
      "#c6ff00",
    );
    expect(observe.mock.calls).not.toEqual(idle);
  }
});

it("cancels pending frames offscreen and tears down observers on disable", () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const context = {
    clearRect: vi.fn(),
    setTransform: vi.fn(),
    beginPath() {},
    moveTo() {},
    lineTo() {},
    stroke() {},
  } as unknown as CanvasRenderingContext2D;
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context);
  vi.spyOn(document, "hidden", "get").mockReturnValue(false);
  let visible!: (entries: { isIntersecting: boolean }[]) => void;
  const disconnect = vi.fn();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(listener: typeof visible) {
        visible = listener;
      }
      observe() {}
      disconnect() {
        disconnect();
      }
    },
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {
        disconnect();
      }
    },
  );
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  const frames = vi.fn((_callback: FrameRequestCallback) => 42);
  const cancel = vi.fn();
  vi.stubGlobal("requestAnimationFrame", frames);
  vi.stubGlobal("cancelAnimationFrame", cancel);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    act(() =>
      root.render(
        <EffectsPage
          back={() => {}}
          reduced={false}
          theme={0}
          background="off"
          setBackground={() => {}}
        />,
      ),
    );
    const toggle = host.querySelector("input")!;
    Object.defineProperties(host.querySelector(".experimental-preview")!, {
      clientWidth: { value: 320 },
      clientHeight: { value: 160 },
    });
    act(() => toggle.click());
    expect(frames).not.toHaveBeenCalled();
    visible([{ isIntersecting: true }]);
    expect(frames).toHaveBeenCalledOnce();
    visible([{ isIntersecting: false }]);
    expect(cancel).toHaveBeenCalledWith(42);
    expect(host.querySelector("output")?.textContent).toBe("Paused");
    act(() => toggle.click());
    expect(disconnect).toHaveBeenCalledTimes(2);
    expect(host.querySelector("canvas")).toBeNull();
    act(() =>
      root.render(
        <EffectsPage
          back={() => {}}
          reduced
          theme={0}
          background="off"
          setBackground={() => {}}
        />,
      ),
    );
    frames.mockClear();
    act(() => toggle.click());
    visible([{ isIntersecting: true }]);
    frames.mock.calls[0][0](100);
    vi.advanceTimersByTime(100);
    expect(context.clearRect).toHaveBeenCalledOnce();
    expect(frames).toHaveBeenCalledOnce();
    expect(host.querySelector("output")?.textContent).toBe("Reduced motion");
  } finally {
    act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.useRealTimers();
  }
});
