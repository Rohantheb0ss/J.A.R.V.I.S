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

export type OrbGaze = { current: ((x: number, y: number) => void) | null };

type Props = {
  gaze?: OrbGaze;
  phase: string;
  reduced: boolean;
  quiet: boolean;
  cinematic?: boolean;
  suspended?: boolean;
  hover?: boolean;
  pressed?: boolean;
  pulse?: number;
  level?: { readonly current: number };
};

function ring(ctx: Brush, front: boolean, angle: number, height: number, color: string,
              amplitude: number, time: number, opacity = 1) {
  ctx.save();
  ctx.translate(100, 104);
  ctx.rotate(angle);
  ctx.beginPath();
  const start = front ? 0 : Math.PI;
  if (amplitude > 0.01) {
    // Distort only the narrow axis. Both halves meet at stationary endpoints.
    for (let i = 0; i <= 96; i++) {
      const t = start + Math.PI * i / 96;
      const wave = 4 * Math.sin(t * 15 + time * 7) + 2 * Math.sin(t * 29 - time * 5);
      ctx.lineTo(83 * Math.cos(t), (height + amplitude * wave) * Math.sin(t));
    }
  } else {
    ctx.ellipse(0, 0, 83, height, 0, start, start + Math.PI);
  }
  ctx.strokeStyle = color;
  ctx.globalAlpha = opacity * (front ? 0.64 : 0.28);
  ctx.lineWidth = 0.85;
  ctx.stroke();
  ctx.setLineDash([0.82, 1.85]);
  ctx.globalAlpha = opacity * (front ? 1 : 0.65);
  ctx.lineWidth = 3;
  ctx.stroke();
  ctx.restore();
}

function sprite(ctx: Brush, x: number, y: number, blink: number, think: number,
                listen: number, speak: number, glow: number, muted: number, time: number,
                curiosity: number, press: number, smile: number) {
  const halo = ctx.createRadialGradient(0, 0, 48, 0, 0, 63);
  halo.addColorStop(0, "#293bffab");
  halo.addColorStop(1, "#293bff00");
  disk(ctx, 0, 0, 63, halo);
  const blue = ctx.createRadialGradient(24, -38, 2, 0, 0, 59);
  blue.addColorStop(0, "#e7eeff");
  blue.addColorStop(0.32, "#858cfb");
  blue.addColorStop(0.58, "#3435ff");
  blue.addColorStop(0.78, "#1210f3");
  blue.addColorStop(1, "#0909a4");
  disk(ctx, 0, 0, 52, blue);
  const violet = Math.max(think * 0.89, speak * 0.60);
  if (violet > 0) {
    const tint = ctx.createRadialGradient(
      18 * Math.sin(time * 0.92), -28 + 7 * Math.cos(time * 0.92), 2, 0, 0, 68);
    tint.addColorStop(0, "#f1eaff");
    tint.addColorStop(0.3, "#a78bfa");
    tint.addColorStop(0.61, "#6557e8");
    tint.addColorStop(0.79, "#315cff");
    tint.addColorStop(1, "#262083");
    ctx.globalAlpha = violet;
    disk(ctx, 0, 0, 52, tint);
  }
  if (glow > 0) {
    ctx.globalAlpha = glow * 0.36;
    disk(ctx, 0, 0, 52, "#c2d0ff");
  }
  if (muted > 0) {
    ctx.globalAlpha = muted * 0.55;
    disk(ctx, 0, 0, 52, "#384163");
  }
  ctx.globalAlpha = 1;
  const rim = ctx.createRadialGradient(0, 0, 39, 0, 0, 52);
  rim.addColorStop(0, "#6169ff00");
  rim.addColorStop(0.8, "#adbbff3a");
  rim.addColorStop(1, "#d7e2ffba");
  disk(ctx, 0, 0, 52, rim);
  if (listen > 0) {
    ctx.globalAlpha = listen;
    const aqua = ctx.createRadialGradient(0, 0, 30, 0, 0, 52);
    aqua.addColorStop(0, "#4eeaff00");
    aqua.addColorStop(1, "#53f3ffbd");
    disk(ctx, 0, 0, 52, aqua);
    ctx.globalAlpha = 1;
  }
  // A single stroke morphs from a vertical capsule into a smiling arch.
  // Keep the endpoints rounded even when the eyelids meet.
  ctx.save();
  ctx.rotate(x * 0.12 + curiosity * x * 0.08);
  ctx.translate(22 * x, -9 + 12 * y - 2 * smile);
  ctx.lineCap = "round";
  ctx.strokeStyle = "white";
  const separation = 19 - 4 * Math.abs(x);
  const closure = Math.max(blink * (1 - smile), press * .76);
  const arch = Math.max(smile, press * .36);
  const width = 9 * arch + 5 * closure;
  ctx.lineWidth = 7.5 - 1.5 * closure - .8 * arch;
  ctx.beginPath();
  for (const side of [-1, 1]) {
    const eye = side * separation;
    const lift = side * (curiosity * (1.8 + 2 * x) - 2.6 * think) * (1 - arch);
    const half = (10 + 2 * listen + curiosity - 3 * think + lift * .42)
      * (1 - closure) * (1 - arch);
    const base = 5 * arch - lift;
    const top = base - 14 * arch;
    ctx.moveTo(eye - width, base + half);
    ctx.bezierCurveTo(eye - width, top + half, eye + width, top - half, eye + width, base - half);
  }
  ctx.stroke();
  ctx.restore();
  // Soften the glint when the right eye looks into it.
  const overlap = Math.min(1, Math.max(0, (x - .04) * 3)) * Math.min(1, Math.max(0, (.36 - y) * 3));
  ctx.globalAlpha = 1 - overlap * .92 * (1 - arch);
  ctx.rotate(-0.55);
  ctx.beginPath();
  ctx.ellipse(43 + x, -9 + y, 4.4, 9, 0, 0, turn);
  ctx.fillStyle = "#ffffffe8";
  ctx.fill();
}

export function GlassOrb(props: Props) {
  const { phase, reduced, quiet, cinematic, pressed, pulse, hover, suspended, gaze } = props;
  const canvas = useRef<HTMLCanvasElement>(null);
  const state = useRef(props);
  const refresh = useRef<() => void>(undefined);
  state.current = props;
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
    let frame = 0, timer = 0, last = 0, frames = 0, start = 0;
    let visible = true, size = 0;
    let targetX = 0, targetY = 0, proximity = 0, near = false;
    let gazeX = 0, gazeY = 0, leanX = 0, leanY = 0, attention = 0;
    let think = 0, listen = 0, speak = 0, press = 0, lag = 0, muted = 0, amplitude = 0;
    let arrival = -Infinity, release = -Infinity, lastPulse = state.current.pulse;
    let nextBlink = performance.now() + 3200 + 2800 * Math.random();
    const active = () => visible && !document.hidden && !state.current.suspended && !!size;
    const stop = () => {
      clearTimeout(timer);
      cancelAnimationFrame(frame);
      frame = timer = 0;
    };
    const wake = () => {
      if (frame || !active()) return;
      clearTimeout(timer);
      timer = 0;
      frame = requestAnimationFrame(render);
    };
    function aim(x: number, y: number, weight: number) {
      if (x === targetX && y === targetY && proximity === weight) return;
      targetX = x;
      targetY = y;
      proximity = weight;
      if (!near && weight > 0.92) {
        near = true;
        arrival = performance.now();
      } else if (weight < 0.8) near = false;
      wake();
    }
    const reset = () => aim(0, 0, 0);
    const look = (event: PointerEvent) => {
      if (!active() || !state.current.cinematic || motion.matches || state.current.reduced) return;
      const box = el.getBoundingClientRect();
      if (!box.width) return;
      const dx = (event.clientX - box.left) / box.width - 0.5;
      const dy = (event.clientY - box.top) / box.width - 0.5;
      const distance = Math.hypot(dx, dy);
      const weight = Math.min(1, Math.max(0, 1.48 - distance));
      const scale = weight / Math.max(0.61, distance);
      aim(dx * scale, dy * scale, weight);
    };
    const render = (now: number) => {
      frame = 0;
      if (!active()) return;
      const { phase, reduced, quiet, cinematic, hover, pressed, level } = state.current;
      const approval = phase === "approval";
      const idle = phase === "ready" || phase === "idle";
      const still = reduced || motion.matches || (!cinematic && !gaze && quiet && idle);
      const silent = approval || phase === "error" || phase === "cancelled";
      const thinking = phase === "thinking" || phase === "executing";
      const listening = phase === "listening" || phase === "voice";
      const speaking = phase === "speaking";
      const dt = Math.min((now - last) || 16, 64) / 1000;
      last = now;
      const t = still ? 0 : now / 1000;
      let settled = true;
      function ease(value: number, goal: number, rate = 12) {
        if (still || Math.abs(goal - value) < 0.002) return goal;
        settled = false;
        return value + (goal - value) * (1 - Math.exp(-rate * dt));
      }
      const focus = (cinematic || !!gaze) && !silent && !thinking && phase !== "streaming";
      let x = focus ? (hover ? 0.42 : targetX) : 0;
      let y = focus ? (hover ? -0.24 : targetY) : 0;
      if (approval) {
        const box = el.getBoundingClientRect();
        const card = document.querySelector("dialog.approval")?.getBoundingClientRect();
        const dx = (card ? card.left + card.width / 2 : innerWidth / 2) - (box.left + box.width / 2);
        const dy = (card ? card.top + card.height / 2 : innerHeight / 2) - (box.top + box.height / 2);
        const divisor = Math.max(Math.hypot(dx, dy), 90);
        x = 0.62 * dx / divisor;
        y = 0.62 * dy / divisor;
      } else if (thinking) {
        y = -0.36;
        if (cinematic && !still) x = -.18 + .12 * Math.sin(t * 1.6);
      } else if (phase === "streaming") x = 0.54;
      gazeX = ease(gazeX, x, 17);
      gazeY = ease(gazeY, y, 17);
      leanX = ease(leanX, gazeX, 10);
      leanY = ease(leanY, gazeY, 10);
      attention = ease(attention, focus ? (hover ? 1 : proximity) : 0);
      think = ease(think, thinking ? 1 : 0, 8);
      listen = ease(listen, listening ? 1 : 0);
      speak = ease(speak, speaking ? 1 : 0);
      muted = ease(muted, silent && !approval ? 1 : 0);
      press = ease(press, pressed && !still ? 1 : 0, 26);
      lag = ease(lag, press, 14);
      const measured = level?.current ?? 0;
      const volume = !still && (listening || speaking) && Number.isFinite(measured)
        ? Math.min(1, Math.max(0, measured)) : 0;
      amplitude = listening || speaking ? ease(amplitude, volume, 15) : 0;
      if (now - nextBlink > 920) nextBlink = now + 3200 + 3800 * Math.random();
      const alive = cinematic && !still && !silent;
      const breath = alive ? Math.max(0, 1 - Math.abs(now - nextBlink) / 920) : 0;
      const blink = alive ? Math.max(0, 1 - Math.abs(now - nextBlink) / 98) : 0;
      const nod = alive ? Math.max(0, 1 - (now - arrival) / 370) : 0;
      const ripple = alive ? Math.max(0, 1 - (now - release) / 485) : 0;
      const lift = Math.sin(nod * Math.PI) * nod * 2 + 1 - Math.cos(breath * Math.PI);
      const compression = press - Math.sin((1 - ripple) * turn) * ripple * 0.54;
      const drift = silent || still || (quiet && idle) ? 0 : 1;
      const tilt = leanX * 0.18 + 0.08 * Math.sin(t * 0.91) * drift + lift * 0.026;
      const height = 26 + drift * 2 * Math.cos(t) + leanY * 4 - compression * 7 + lift;
      const cross = cinematic ? think * (0.49 + 0.08 * Math.sin(t * 1.25)) : 0;
      const tint = approval ? "#ffcc84" : listening ? "#99f6ff" : thinking ? "#ddd4ff" : "#f3f8ff";
      const orbit = (front: boolean) => {
        if (cross) ring(ctx, front, tilt - cross, height - 1, "#acbcff", 0, t, think * 0.88);
        ring(ctx, front, tilt + cross, height, tint, amplitude, t);
      };
      ctx.clearRect(0, 0, 200, 200);
      ctx.save();
      ctx.translate(100, 100);
      ctx.scale(1 + compression * 0.011, 1 - compression * 0.039);
      ctx.translate(-100, -100);
      orbit(false);
      ctx.save();
      ctx.translate(100 + leanX * 6, 104 + leanY * 5 - lift + lag * 3 + drift * Math.sin(t * 1.25));
      const grin = Math.min(1, (1 - ripple) * 6, ripple * 2.6);
      sprite(ctx, gazeX, gazeY, blink, think, listen, speak,
        attention * 0.45 + amplitude * 0.65, muted, t,
        attention * (1 - listen), press, grin * grin * (3 - 2 * grin));
      ctx.restore();
      orbit(true);
      ctx.translate(100, 100);
      ctx.rotate(leanX * 0.16 + leanY * 0.045 + lift * 0.023 + drift * Math.sin(t * 0.6) * 0.04);
      ctx.drawImage(glass, -100, -100, 200, 200);
      if (ripple) {
        ctx.globalAlpha = ripple * ripple;
        ctx.beginPath();
        ctx.arc(0, 0, 95 - ripple * 17, 0, turn);
        ctx.strokeStyle = "#efffff";
        ctx.shadowColor = "#95cfff";
        ctx.shadowBlur = 6;
        ctx.lineWidth = 2.5;
        ctx.stroke();
      }
      ctx.restore();

      if (still || (settled && !drift && !ripple && !nod && !breath)) {
        frames = start = 0;
        if (alive) timer = window.setTimeout(wake, Math.max(1, nextBlink - now - 919));
        return;
      }
      if (!start) start = now;
      if (now - start >= 2000) {
        el.dataset.fps = ((1000 * frames) / (now - start)).toFixed(1);
        start = now;
        frames = 0;
      }
      frames++;
      const interactive = !settled || nod || ripple || Math.abs(now - nextBlink) < 140;
      timer = window.setTimeout(wake, interactive ? 10 : quiet && idle ? 35 : 22);
    };
    const resize = () => {
      stop();
      const side = Math.min(800, Math.round(el.clientWidth * Math.min(devicePixelRatio, 2)));
      if (!side) { size = 0; return; }
      if (size !== side) {
        glass.width = glass.height = el.width = el.height = size = side;
        layer.scale(size / 200, size / 200);
        shell(layer);
        ctx.scale(size / 200, size / 200);
      }
      wake();
    };
    function update() {
      if (lastPulse !== state.current.pulse) {
        lastPulse = state.current.pulse;
        if (lastPulse && active()) release = performance.now();
      }
      if (!active() || motion.matches || state.current.reduced) reset();
      if (active()) wake();
      else stop();
    }
    refresh.current = update;
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    const visibility = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      update();
    });
    visibility.observe(el);
    // The native shortcut sees the pointer beyond the WebView's tiny hit region.
    if (gaze) {
      gaze.current = (x, y) => {
        if (active() && !motion.matches && !state.current.reduced) aim(x, y, 0);
      };
    } else {
      window.addEventListener("pointermove", look, { passive: true });
      document.addEventListener("pointerleave", reset);
    }
    window.addEventListener("blur", reset);
    document.addEventListener("visibilitychange", update);
    motion.addEventListener("change", update);
    resize();
    return () => {
      if (gaze) gaze.current = null;
      refresh.current = undefined;
      size = 0;
      stop();
      observer.disconnect();
      visibility.disconnect();
      window.removeEventListener("pointermove", look);
      window.removeEventListener("blur", reset);
      document.removeEventListener("pointerleave", reset);
      document.removeEventListener("visibilitychange", update);
      motion.removeEventListener("change", update);
      glass.width = glass.height = el.width = el.height = 1;
    };
  }, [gaze]);
  useEffect(() => {
    refresh.current?.();
  }, [phase, reduced, quiet, cinematic, pressed, pulse, hover, suspended]);
  return (
    <div className={"orb glass-orb " + phase + (cinematic ? " cinematic" : "")} aria-label={"Assistant " + phase}>
      <canvas ref={canvas} aria-hidden="true" />
    </div>
  );
}
