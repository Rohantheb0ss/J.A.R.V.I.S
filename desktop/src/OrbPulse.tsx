import { useLayoutEffect, useRef, useState } from "react";
import "./OrbPulse.css";

// A pulse lives only for the trip from the shell to the rim. SVG measures
// distance along both curves, so the animation needs no per-frame JS.
export function OrbPulse({ sequence }: { sequence: number }) {
  const right = sequence % 2 === 0;
  const [{angle, sweep}] = useState(() => ({angle: .32 + .52 * Math.random(), sweep: Math.random()}));
  const svg = useRef<SVGSVGElement>(null);
  const [done, setDone] = useState(false);
  const [trace, setTrace] = useState<{
    path: string;
    transform?: string;
    rim: { x: number; y: number; width: number; height: number; rx: number };
  }>();
  const finish = () => setDone(true);

  useLayoutEffect(() => {
    const layer = svg.current;
    const area = layer?.parentElement;
    const welcome = area?.querySelector(".welcome");
    const orb = welcome?.querySelector(".glass-orb");
    const form = area?.querySelector(".command");
    const rim = form?.querySelector(".command-rim");
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    if (done) return;
    if (!layer || !area || !welcome || !orb || !form || !rim || motion.matches || document.hidden || !window.ResizeObserver) {
      finish();
      return;
    }

    const measure = () => {
      const origin = layer.getBoundingClientRect();
      const ball = orb.getBoundingClientRect();
      const edge = rim.getBoundingClientRect();
      const inset = parseFloat(getComputedStyle(rim).paddingLeft) / 2 || 1;
      const x = edge.left - origin.left + inset, y = edge.top - origin.top + inset;
      const width = edge.width - 2 * inset, height = edge.height - 2 * inset;
      if (!ball.width || width <= 0 || height <= 0) return finish();
      const radius = parseFloat(getComputedStyle(form).borderTopLeftRadius) || 16;
      const rx = Math.min(radius - inset, height / 2, width / 2);
      // Reflect the entire trip around the prompt, including its rounded lap.
      // Sample the launch and sweep only once per click so resize can't reroll them.
      const axis = 2 * x + width;
      const cx = ball.left - origin.left + ball.width / 2;
      const shell = ball.width * .44;
      const sx = (right ? axis - cx : cx) - shell * Math.cos(angle);
      const sy = ball.top - origin.top + ball.height / 2 + shell * Math.sin(angle);
      if (sy >= y - 30 || sy <= 0) return finish();
      const gutter = Math.max(5, x - 12);
      const lane = Math.max(5, gutter - sweep * Math.min(110, gutter));
      const bend = Math.min(y - 30, sy + 55 + sweep * 78);
      const reach = sx - (sx - lane) * (.2 + .46 * sweep);
      const drop = (y - 24 - bend) / 3;
      setTrace({
        path: `M${sx} ${sy} C${reach} ${sy + 8},${lane} ${sy},${lane} ${bend} `
          + `C${lane} ${bend + drop},${gutter} ${y - 24 - drop},${gutter} ${y - 24} Q${gutter} ${y},${x + rx} ${y}`,
        transform: right ? `translate(${axis} 0) scale(-1 1)` : undefined,
        rim: { x, y, width, height, rx },
      });
    };
    measure();
    const observer = new ResizeObserver(measure);
    for (const element of [area, welcome, orb, form, rim]) observer.observe(element);
    area.addEventListener("scroll", measure, true);
    document.addEventListener("visibilitychange", finish);
    motion.addEventListener("change", finish);
    return () => {
      observer.disconnect();
      area.removeEventListener("scroll", measure, true);
      document.removeEventListener("visibilitychange", finish);
      motion.removeEventListener("change", finish);
    };
  }, [done, right, angle, sweep]);

  if (done) return null;
  return <svg ref={svg} className="orb-pulse" aria-hidden="true" focusable="false">
    {trace && ["glow", "tail", "spark"].map(layer => (
      <g key={layer} className={layer} transform={trace.transform}>
        <path d={trace.path} pathLength={1000} />
        <rect {...trace.rim} pathLength={1000} onAnimationEnd={layer === "glow" ? finish : undefined} />
      </g>
    ))}
  </svg>;
}
