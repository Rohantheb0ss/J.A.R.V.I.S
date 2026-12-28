// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { GlassOrb } from "./GlassOrb";

function fixture() {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const translate = vi.fn(), curve = vi.fn(), ellipse = vi.fn(), lineTo = vi.fn(), clear = vi.fn(), addColorStop = vi.fn();
  const context = new Proxy({
    translate, createRadialGradient: () => ({ addColorStop }), clearRect: clear, lineTo, ellipse, bezierCurveTo: curve,
  }, { get: (target, key) => Reflect.get(target, key) ?? (() => {}) });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "clientWidth", "get").mockReturnValue(260);
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(false);
  const media = { matches: false, addEventListener() {}, removeEventListener() {} };
  vi.stubGlobal("matchMedia", () => media);
  const disconnect = vi.fn();
  let visibility!: (entries: { isIntersecting: boolean }[]) => void;
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect = disconnect; });
  vi.stubGlobal("IntersectionObserver", class {
    constructor(handler: typeof visibility) { visibility = handler; }
    observe() {} disconnect = disconnect;
  });
  const frames = new Map<number, FrameRequestCallback>();
  let id = 0;
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => { frames.set(++id, cb); return id; });
  vi.stubGlobal("cancelAnimationFrame", (n: number) => frames.delete(n));
  const host = document.createElement("div");
  const root = createRoot(host);
  const render = (props: Partial<Parameters<typeof GlassOrb>[0]> = {}) => act(() =>
    root.render(<GlassOrb phase="idle" cinematic quiet reduced={false} {...props} />));
  function tick() {
    vi.advanceTimersByTime(32);
    expect(frames.size).toBe(1);
    const [n, cb] = [...frames][0];
    frames.delete(n);
    cb(performance.now());
  }
  function close() {
    act(() => root.unmount());
    const left = frames.size + vi.getTimerCount();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
    expect(left).toBe(0);
    expect(disconnect).toHaveBeenCalledTimes(2);
  }
  return { translate, render, tick, hidden, media, frames, curve, ellipse, lineTo, clear, close,
    visible: (isIntersecting: boolean) => visibility([{ isIntersecting }]) };
}

it("curves both eyes on release, settles, and keeps reduced motion still", () => {
  const f = fixture();
  try {
    f.render({ pulse: 0 });
    f.tick();
    const span = () => {
      const [x1,,x2] = f.curve.mock.calls.at(-1)!;
      return x2 - x1;
    };
    expect(span()).toBe(0);
    f.render({ pulse: 1 });
    for (let i = 0; i < 5; i++) f.tick();
    expect(span()).toBeGreaterThan(12);
    expect(f.curve.mock.calls.at(-2)![2] - f.curve.mock.calls.at(-2)![0]).toBeGreaterThan(12);
    for (let i = 0; i < 11; i++) f.tick();
    expect(span()).toBe(0);
    f.render({ pulse: 2, reduced: true });
    f.tick();
    expect(span()).toBe(0);
    expect(f.frames.size + vi.getTimerCount()).toBe(0);
  } finally { f.close(); }
});

it("pauses offscreen, hidden and minimized, without remounting on phase changes", () => {
  const f = fixture();
  try {
    f.render({ phase: "thinking" });
    f.visible(true);
    f.tick();
    f.visible(false);
    vi.advanceTimersByTime(5000);
    expect(f.frames.size).toBe(0);
    f.visible(true);
    f.tick();
    f.hidden.mockReturnValue(true);
    document.dispatchEvent(new Event("visibilitychange"));
    f.render({ phase: "speaking" });
    expect(f.frames.size + vi.getTimerCount()).toBe(0);
    f.hidden.mockReturnValue(false);
    document.dispatchEvent(new Event("visibilitychange"));
    f.tick();
    f.render({ suspended: true });
    expect(f.frames.size + vi.getTimerCount()).toBe(0);
    f.render();
    f.tick();
  } finally { f.close(); }
});

it("draws a static crossed orbit in reduced motion and updates once on change", () => {
  const f = fixture();
  try {
    f.media.matches = true;
    f.render({ phase: "thinking" });
    f.visible(true);
    f.tick();
    expect(f.ellipse.mock.calls.filter(call => call[2] > 70)).toHaveLength(4);
    expect(f.frames.size + vi.getTimerCount()).toBe(0);
    f.ellipse.mockClear();
    f.render({ phase: "streaming" });
    f.tick();
    expect(f.ellipse.mock.calls.filter(call => call[2] > 70)).toHaveLength(2);
    expect(f.frames.size + vi.getTimerCount()).toBe(0);
  } finally { f.close(); }
});

it("uses measured level only in a voice phase and quiet compact orbs sleep", () => {
  const f = fixture();
  try {
    const level = { current: 0 };
    f.render({ phase: "listening", level });
    f.visible(true);
    f.tick();
    expect(f.lineTo.mock.calls.length).toBeLessThan(10);
    f.lineTo.mockClear();
    level.current = 0.85;
    f.tick();
    expect(f.lineTo.mock.calls.length).toBeGreaterThan(40);
    f.lineTo.mockClear();
    f.render({ cinematic: false, level });
    f.tick();
    expect(f.lineTo.mock.calls.length).toBeLessThan(10);
    expect(f.frames.size + vi.getTimerCount()).toBe(0);
  } finally { f.close(); }
});

it("lets a compact orb follow an external gaze even outside its webview and detaches on close",()=>{
  const f=fixture();
  const gaze={current:null as ((x:number,y:number)=>void)|null};
  try {
    f.render({cinematic:false,gaze});
    f.tick();
    const eyes=()=>[...f.translate.mock.calls].reverse().find(([,y])=>y<0 && y>-30)![0];
    expect(eyes()).toBe(0);
    gaze.current!(1,0);
    f.tick();
    expect(eyes()).toBeGreaterThan(0);
    gaze.current!(-1,0);
    for(let i=0;i<4;i++) f.tick();
    expect(eyes()).toBeLessThan(0);
    f.render({cinematic:false,gaze,reduced:true});
    f.tick();
    gaze.current!(1,0);
    expect(f.frames.size).toBe(0);
  } finally { f.close(); }
  expect(gaze.current).toBeNull();
});
