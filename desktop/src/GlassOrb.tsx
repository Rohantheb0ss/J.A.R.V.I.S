import { useEffect, useRef } from "react";

type Brush = CanvasRenderingContext2D;
const turn = Math.PI * 2;

function disk(ctx: Brush, x: number, y: number, radius: number, color: string | CanvasGradient) {
  ctx.beginPath();
  ctx.arc(x, y, radius, 0, turn);
  ctx.fillStyle = color;
  ctx.fill();
}

// Draw in a 200-unit square so the floating window and workspace share the same optics.
function shell(ctx: Brush) {
  const edge = ctx.createRadialGradient(100, 100, 58, 100, 100, 89);
  edge.addColorStop(0, "#11192b00");
  edge.addColorStop(0.61, "#53688918");
  edge.addColorStop(0.88, "#b7caff59");
  edge.addColorStop(0.96, "#fffd");
  edge.addColorStop(1, "#ffffff10");
  disk(ctx, 100, 100, 89, edge);
  const light = ctx.createRadialGradient(101, 49, 66, 101, 49, 139);
  light.addColorStop(0, "#838fa500");
  light.addColorStop(0.64, "#9caaca33");
  light.addColorStop(0.91, "#dbebffac");
  light.addColorStop(1, "#fff");
  disk(ctx, 100, 100, 88, light);
  ctx.lineWidth = 1.4;
  ctx.strokeStyle = "#f5fafff5";
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(100, 100, 85, -2.94, -0.13);
  ctx.strokeStyle = "#fffb";
  ctx.stroke();
  ctx.lineCap = "round";
  ctx.beginPath();
  ctx.arc(100, 100, 82, 0.45, 2.45);
  ctx.strokeStyle = "#b5d2ff75";
  ctx.lineWidth = 2.4;
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(100, 100, 84, 1.85, 2.56);
  ctx.strokeStyle = "#ffffffb5";
  ctx.lineWidth = 1.6;
  ctx.stroke();
  ctx.shadowColor = "white";
  ctx.shadowBlur = 5;
  for (const [start, end, thickness] of [
    [-1.64, -1.56, 3], [-1.46, -1.15, 5.5], [-1.09, -0.96, 3], [-0.84, -0.53, 7],
  ]) {
    ctx.beginPath();
    ctx.arc(100, 100, 79, start, end);
    ctx.lineWidth = thickness;
    ctx.strokeStyle = "#fff";
    ctx.stroke();
  }
  ctx.shadowBlur = 0;
}

function ring(ctx: Brush, front: boolean, angle: number, height: number) {
  ctx.save();
  ctx.translate(100, 106);
  ctx.rotate(angle);
  ctx.beginPath();
  ctx.ellipse(0, 0, 84, height, 0, front ? 0 : Math.PI, front ? Math.PI : turn);
  ctx.strokeStyle = front ? "#f3f8ff" : "#bfd2ff88";
  ctx.lineWidth = 1.1;
  ctx.stroke();
  ctx.setLineDash([0.85, 1.75]);
  ctx.lineWidth = 3.2;
  ctx.strokeStyle = front ? "#fff" : "#dce4ffbc";
  ctx.stroke();
  ctx.restore();
}

function sprite(ctx: Brush, x: number, y: number, gazeX: number, gazeY: number, energy: number) {
  ctx.save();
  ctx.translate(x, y);
  const blue = ctx.createRadialGradient(24, -38, 2, 0, 0, 59);
  blue.addColorStop(0, "#e7eeff");
  blue.addColorStop(0.32, "#858cfb");
  blue.addColorStop(0.58, "#3435ff");
  blue.addColorStop(0.78, "#1210f3");
  blue.addColorStop(1, "#0909a4");
  ctx.shadowColor = "#293bff";
  ctx.shadowBlur = 12;
  disk(ctx, 0, 0, 52, blue);
  ctx.shadowBlur = 0;
  const rim = ctx.createRadialGradient(0, 0, 39, 0, 0, 52);
  rim.addColorStop(0, "#6169ff00");
  rim.addColorStop(0.8, "#adbbff3a");
  rim.addColorStop(1, "#d7e2ffba");
  disk(ctx, 0, 0, 52, rim);
  ctx.rotate(gazeX * 0.15);
  ctx.lineCap = "round";
  ctx.strokeStyle = "white";
  ctx.shadowColor = "#fff";
  ctx.shadowBlur = 4;
  ctx.lineWidth = 7.5;
  for (const side of [-1, 1]) {
    const eye = 25 * gazeX + side * (19 - 4 * Math.abs(gazeX));
    const center = -9 + 15 * gazeY;
    const half = 10 + energy * 3;
    ctx.beginPath();
    ctx.moveTo(eye, center - half);
    ctx.lineTo(eye, center + half);
    ctx.stroke();
  }
  ctx.shadowBlur = 0;
  ctx.rotate(-gazeX * 0.15);
  ctx.rotate(-0.55);
  ctx.beginPath();
  ctx.ellipse(43, -9, 4.4, 9, 0, 0, turn);
  ctx.fillStyle = "#ffffffe8";
  ctx.fill();
  ctx.restore();
}

export function GlassOrb({ phase, reduced, quiet }: { phase: string; reduced: boolean; quiet: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const state = useRef(phase);
  state.current = phase;
  useEffect(() => {
    const el = canvas.current!;
    const ctx = el.getContext("2d");
    const glass = document.createElement("canvas");
    const layer = glass.getContext("2d");
    if (!ctx || !layer) {
      el.dataset.fallback = "true";
      return;
    }
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    let frame = 0, timer = 0, start = 0, frames = 0;
    let targetX = 0, targetY = 0, gazeX = 0, gazeY = 0;
    const wake = () => {
      if (!frame && !timer && !document.hidden) frame = requestAnimationFrame(render);
    };
    const look = (event: PointerEvent) => {
      if (reduced || motion.matches) return;
      const bounds = el.getBoundingClientRect();
      const dx = event.clientX - bounds.left - bounds.width / 2;
      const dy = event.clientY - bounds.top - bounds.height / 2;
      const distance = Math.max(bounds.width * 0.75, Math.hypot(dx, dy));
      targetX = dx / distance;
      targetY = dy / distance;
      wake();
    };
    const reset = () => {
      targetX = targetY = 0;
      wake();
    };
    const render = (now: number) => {
      frame = timer = 0;
      if (document.hidden) return;
      const still = reduced || motion.matches;
      const energy = ["idle", "ready"].includes(state.current) ? 0 : 1;
      const resting = quiet && !energy;
      const time = still || resting ? 0 : now / 1000;
      gazeX += (targetX - gazeX) * 0.17;
      gazeY += (targetY - gazeY) * 0.17;
      const x = still ? 0 : Math.max(-1, Math.min(1, gazeX + 0.12 * Math.sin(time * 1.4)));
      const y = still ? 0 : gazeY;
      const angle = 0.11 * Math.sin(time * 1.3) + x * 0.09;
      const height = 26 + 5 * Math.sin(time * 1.6) + 2 * energy;
      ctx.clearRect(0, 0, 200, 200);
      ctx.save();
      ctx.translate(0, 5 * Math.sin(time * 1.6));
      ring(ctx, false, angle, height);
      sprite(ctx, 100 + x * 4, 104 + 3 * Math.sin(time * 2.1), x, y, energy);
      ring(ctx, true, angle, height);
      ctx.drawImage(glass, 0, 0, 200, 200);
      ctx.restore();
      if (still || (resting && Math.hypot(targetX - gazeX, targetY - gazeY) < 0.01)) {
        start = frames = 0;
        return;
      }
      if (!start) start = now;
      if (now - start >= 2000) {
        el.dataset.fps = ((1000 * frames) / (now - start)).toFixed(1);
        start = now;
        frames = 0;
      }
      frames++;
      timer = window.setTimeout(() => { frame = requestAnimationFrame(render); }, energy ? 12 : 26);
    };
    const stop = () => {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      frame = timer = 0;
    };
    const resize = () => {
      stop();
      if (document.hidden) return;
      start = frames = 0;
      const size = Math.min(800, Math.round(el.clientWidth * Math.min(devicePixelRatio, 2)));
      if (!size) return;
      glass.width = glass.height = el.width = el.height = size;
      layer.scale(size / 200, size / 200);
      shell(layer);
      ctx.scale(size / 200, size / 200);
      frame = requestAnimationFrame(render);
    };
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    window.addEventListener("pointermove", look, { passive: true });
    window.addEventListener("blur", reset);
    document.addEventListener("visibilitychange", resize);
    motion.addEventListener("change", resize);
    resize();
    return () => {
      stop();
      observer.disconnect();
      window.removeEventListener("pointermove", look);
      window.removeEventListener("blur", reset);
      document.removeEventListener("visibilitychange", resize);
      motion.removeEventListener("change", resize);
      glass.width = glass.height = el.width = el.height = 1;
    };
  }, [reduced, quiet, quiet && phase]);
  return (
    <div className={"orb glass-orb " + phase} aria-label={"Assistant " + phase}>
      <canvas ref={canvas} aria-hidden="true" />
    </div>
  );
}
