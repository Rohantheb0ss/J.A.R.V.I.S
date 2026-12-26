// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { EffectCanvas, EffectsPage } from "./ExperimentalEffects";
import { createRipple, painters } from "./effectPainters";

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

it("opens the click blob into two wavy rings and stops after the wave passes", () => {
  const fillText = vi.fn((_glyph: string, _x: number, _y: number) => {});
  const ctx = { fillText } as unknown as CanvasRenderingContext2D;
  const pointer = { x: 700, y: 200, active: false, ink: "#1c1d1e", ripples: [{ x: 350, y: 300, start: 1, lobes: 5, angle: 0, rotation: 1, spacing: 30 }] };
  function distances(time: number) {
    fillText.mockClear();
    painters.ascii(ctx, 900, 600, time, pointer, "", "");
    return fillText.mock.calls.map(([, x, y]) => Math.hypot(x - 350, y - 300));
  }
  const launch = distances(1);
  const early = distances(1.08);
  const late = distances(1.45);
  expect(Math.min(...launch)).toBeLessThan(10);
  expect(Math.max(...launch)).toBeGreaterThan(90);
  expect(Math.min(...early)).toBeGreaterThan(Math.min(...launch));
  expect(Math.min(...late)).toBeGreaterThan(Math.max(...launch));
  expect(Math.max(...late)).toBeGreaterThan(Math.max(...early));
  expect(ctx.fillStyle).toBe(pointer.ink);
  expect(Math.max(...late)).toBeLessThan(220);
  expect(Math.max(...late) - Math.min(...late)).toBeGreaterThan(50);
  expect(late.some(d => d < 158)).toBe(true);
  expect(late.some(d => d > 180)).toBe(true);
  expect(distances(2)).toEqual([]);
});

it("bridges nearby ripples without painting shared letters twice", () => {
  const wave = { x: 300, y: 300, start: 1, lobes: 5, angle: 0, rotation: 1, spacing: 30 };
  const second = { ...wave, x: 620, lobes: 4, angle: 0.4 };
  function cells(ripples: typeof wave[]) {
    const fillText = vi.fn((_glyph: string, _x: number, _y: number) => {});
    const ctx = { fillText } as unknown as CanvasRenderingContext2D;
    painters.ascii(ctx, 900, 600, 1.35, {
      x: 0, y: 0, active: false, ink: "#1c1d1e", rippleInk: "#353638", ripples,
    }, "", "");
    expect(ctx.fillStyle).toBe("#353638");
    const positions = fillText.mock.calls.map(([, x, y]) => `${x},${y}`);
    expect(new Set(positions).size).toBe(positions.length);
    return positions;
  }
  const separate = new Set([...cells([wave]), ...cells([second])]);
  const joined = cells([wave, second]);
  expect(joined.some(cell => !separate.has(cell))).toBe(true);
  expect(joined).toEqual(cells([wave, second]));
});

it("varies consecutive clicks at the same point and keeps each wave stable", () => {
  const random = vi.spyOn(Math, "random").mockReturnValue(0.5);
  try {
    const first = createRipple(350, 300, 1);
    const next = createRipple(350, 300, 1, first.lobes);
    expect(next.lobes).not.toBe(first.lobes);
    function cells(wave: typeof first) {
      const fillText = vi.fn();
      const ctx = { fillText } as unknown as CanvasRenderingContext2D;
      painters.ascii(ctx, 900, 600, 1.35, { x: 0, y: 0, active: false, ripples: [wave] }, "", "");
      return fillText.mock.calls;
    }
    expect(cells(first)).toEqual(cells(first));
    expect(cells(next)).not.toEqual(cells(first));
  } finally {
    random.mockRestore();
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

    Object.defineProperties(host, {
      clientWidth: { value: 640 },
      clientHeight: { value: 480 },
    });
    const showBackground = (reduced: boolean) => {
      act(() => root.render(<><EffectCanvas effect="ascii" theme={0} reduced={reduced} background /><button>Control</button></>));
      visible([{ isIntersecting: true }]);
      frames.mock.calls.at(-1)![0](200);
      frames.mockClear();
    };
    const press = (target: Element) => target.dispatchEvent(
      new MouseEvent("pointerdown", { bubbles: true, clientX: 200, clientY: 150 }),
    );
    showBackground(false);
    press(host.querySelector("button")!);
    expect(frames).not.toHaveBeenCalled();
    press(host);
    expect(frames).toHaveBeenCalledOnce();
    host.dispatchEvent(new Event("pointerleave"));
    expect(cancel).toHaveBeenCalledWith(42);
    showBackground(true);
    press(host);
    expect(frames).not.toHaveBeenCalled();
  } finally {
    act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.useRealTimers();
  }
});
