import { useEffect, useRef, useState } from "react";
import { createRipple, painters, rippleDuration, type Effect, type Ripple } from "./effectPainters";

const effects = {
  rings: {
    name: "Cursor Ring Field",
    hint: "Move the pointer to light and displace the capsules.",
  },
  waves: {
    name: "Character Waves",
    hint: "Move the pointer to send ripples through the characters.",
  },
} as const;
const effectIds = ["rings", "waves"] as const;
const themes = [
  "Electric Violet / Acid Lime",
  "Ultra Blue / Electric Tangerine",
  "Hyper Purple / Solar Yellow",
];

export type BackgroundEffect = Effect | "off";

export function EffectCanvas({
  effect,
  reduced,
  theme,
  background = false,
}: {
  effect: Effect;
  reduced: boolean;
  theme: number;
  background?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const stats = useRef<HTMLOutputElement>(null);
  useEffect(() => {
    const el = canvas.current!;
    const status = stats.current;
    const area = el.parentElement!;
    const context = el.getContext("2d");
    if (!context) {
      el.dataset.fallback = "true";
      if (status) status.value = "Static fallback";
      return;
    }
    const ctx = context;
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const style = getComputedStyle(el);
    const tone = style.getPropertyValue("--tone").trim();
    const accent = style.getPropertyValue("--accent").trim();
    const paint = painters[effect];
    const pointer = {
      x: 0, y: 0, active: false, pullX: 0, pullY: 0,
      ink: style.getPropertyValue("--ascii-ink").trim(),
      rippleInk: style.getPropertyValue("--ascii-ripple").trim(),
      ripples: [] as Ripple[],
    };
    const target = { x: 0, y: 0 };
    let previousLobes: number | undefined;
    let visible = false;
    let width = 0,
      height = 0,
      frame = 0,
      timer = 0;
    let time = 0,
      last = 0,
      first = 0,
      draws = 0;

    function stop() {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      frame = timer = 0;
      last = first = draws = 0;
    }
    function render(now: number) {
      frame = timer = 0;
      if (!visible || document.hidden || !width || !height) return;
      if (last) time += Math.min(80, now - last) / 1000;
      last = now;
      const dx = target.x - pointer.x;
      const dy = target.y - pointer.y;
      if (effect === "ascii") {
        const stretch = 0.17 / Math.max(60, Math.hypot(dx, dy));
        pointer.pullX = dx * stretch;
        pointer.pullY = dy * stretch;
      }
      pointer.x += dx * 0.38;
      pointer.y += dy * 0.38;
      ctx.clearRect(0, 0, width, height);
      if (effect === "ascii") {
        pointer.ripples = pointer.ripples.filter(wave => time - wave.start < rippleDuration);
        if (!pointer.active && !pointer.ripples.length) return;
      }
      paint(ctx, width, height, time, pointer, tone, accent);
      if (reduced || motion.matches) return;
      if (!first) first = now;
      if (++draws > 1 && now - first >= 1800) {
        if (status)
          status.value = `${Math.round(((draws - 1) * 1000) / (now - first))} FPS`;
        first = now;
        draws = 1;
      }
      timer = window.setTimeout(() => {
        frame = requestAnimationFrame(render);
      }, 26);
    }
    function leave() {
      pointer.active = false;
      if (effect === "ascii") {
        pointer.ripples.length = 0;
        stop();
        ctx.clearRect(0, 0, width, height);
      }
    }
    function restart() {
      stop();
      const still = reduced || motion.matches;
      if (still || document.hidden || !visible) leave();
      if (status)
        status.value = still
          ? "Reduced motion"
          : visible && !document.hidden
            ? "Measuring FPS"
            : "Paused";
      if (visible && !document.hidden) frame = requestAnimationFrame(render);
    }
    function resize() {
      width = area.clientWidth;
      height = area.clientHeight;
      const scale = Math.min(
        window.devicePixelRatio || 1,
        1.5,
        (effect === "ascii" ? 2400 : 1200) / Math.max(width, height, 1),
      );
      el.width = Math.max(1, Math.round(width * scale));
      el.height = Math.max(1, Math.round(height * scale));
      ctx.setTransform(scale, 0, 0, scale, 0, 0);
      restart();
    }
    function move(event: PointerEvent) {
      if (!visible || reduced || motion.matches) return;
      const bounds = area.getBoundingClientRect();
      target.x = event.clientX - bounds.left;
      target.y = event.clientY - bounds.top;
      if (!pointer.active) {
        pointer.x = target.x;
        pointer.y = target.y;
        if (effect === "ascii" && !frame && !timer)
          frame = requestAnimationFrame(render);
      }
      pointer.active = true;
    }
    function ripple(event: PointerEvent) {
      if (!visible || document.hidden || reduced || motion.matches || event.button !== 0) return;
      if (!(event.target instanceof Element) || event.target.closest(
        "button, a, input, textarea, select, label, [role=button], [contenteditable], .orb, .composer, article, .console, .voice, .error, header, h1, p, small"
      )) return;
      const bounds = area.getBoundingClientRect();
      if (pointer.ripples.length === 3) pointer.ripples.shift();
      const wave = createRipple(event.clientX - bounds.left, event.clientY - bounds.top, time, previousLobes);
      previousLobes = wave.lobes;
      pointer.ripples.push(wave);
      if (!frame && !timer) frame = requestAnimationFrame(render);
    }
    const observer = new ResizeObserver(resize);
    const intersection = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      restart();
    });
    observer.observe(area);
    intersection.observe(area);
    window.addEventListener("resize", resize);
    document.addEventListener("visibilitychange", restart);
    motion.addEventListener("change", restart);
    area.addEventListener("pointermove", move, { passive: true });
    area.addEventListener("pointerleave", leave);
    if (background && effect === "ascii") area.addEventListener("pointerdown", ripple, { passive: true });
    resize();
    return () => {
      stop();
      observer.disconnect();
      intersection.disconnect();
      window.removeEventListener("resize", resize);
      document.removeEventListener("visibilitychange", restart);
      motion.removeEventListener("change", restart);
      area.removeEventListener("pointermove", move);
      area.removeEventListener("pointerleave", leave);
      area.removeEventListener("pointerdown", ripple);
      el.width = el.height = 1;
    };
  }, [background, effect, reduced, theme]);

  return (
    <>
      <canvas
        className={
          background
            ? "experimental-canvas experimental-background"
            : "experimental-canvas"
        }
        data-effect={effect}
        ref={canvas}
        aria-hidden="true"
      />
      {!background && (
        <output className="experimental-stats" ref={stats} aria-live="off" />
      )}
    </>
  );
}

export function EffectsPage({
  back,
  reduced,
  theme,
  background,
  setBackground,
}: {
  back: () => void;
  reduced: boolean;
  theme: number;
  background: BackgroundEffect;
  setBackground: (effect: BackgroundEffect) => void;
}) {
  const [enabled, setEnabled] = useState({ rings: false, waves: false });
  const [palette, setPalette] = useState(theme);
  return (
    <section className="experimental-effects" data-theme={palette}>
      <button type="button" onClick={back}>
        Back to Settings
      </button>
      <h2>Experimental Effects</h2>
      <p>
        Independent implementations inspired by Originkit. Enable one at a time
        to compare FPS.
      </p>
      <label>
        Preview theme
        <select
          value={palette}
          onChange={(event) => setPalette(Number(event.target.value))}
        >
          {themes.map((name, index) => (
            <option key={name} value={index}>
              {name}
            </option>
          ))}
        </select>
      </label>
      <label>
        App background
        <select
          value={background}
          onChange={(event) => {
            const effect = event.currentTarget.value;
            setBackground(
              effect === "rings" || effect === "waves" || effect === "ascii"
                ? effect
                : "off",
            );
          }}
        >
          <option value="off">Off</option>
          <option value="ascii">ASCII reveal</option>
          {effectIds.map((id) => (
            <option key={id} value={id}>
              {effects[id].name}
            </option>
          ))}
        </select>
      </label>
      {effectIds.map((id) => (
        <section className="experimental-card" key={id}>
          <label>
            {effects[id].name}
            <input
              type="checkbox"
              checked={enabled[id]}
              onChange={(event) => {
                const checked = event.target.checked;
                setEnabled((current) => ({ ...current, [id]: checked }));
              }}
            />
          </label>
          <div
            className="experimental-preview"
            aria-label={`${effects[id].name} preview`}
          >
            {enabled[id] ? (
              <EffectCanvas effect={id} reduced={reduced} theme={palette} />
            ) : (
              <span>Preview off</span>
            )}
          </div>
          {enabled[id] && <small>{effects[id].hint}</small>}
        </section>
      ))}
    </section>
  );
}
