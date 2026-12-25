import { useEffect, useRef } from "react";

const vertex = `
attribute vec2 seed;
uniform float clock,energy,scale;
uniform vec3 tint,accent;
varying vec4 color;
void main(){
 float y=seed.x, a=seed.y+clock*.15;
 float r=sqrt(1.-y*y);
 float band=sin(a*3.+y*13.+clock*.64);
 float pulse=energy*.035*sin(clock*3.+a*2.+y*5.);
 vec3 p=vec3(r*cos(a),y,r*sin(a));
 float twist=.4*y+.13*band+.12*sin(clock*.33+y*5.);
 p.yz=mat2(cos(twist),sin(twist),-sin(twist),cos(twist))*p.yz;
 p.xy=mat2(.93,.367,-.367,.93)*p.xy;
 p*=.78+.018*band+pulse;
 float light=smoothstep(-.5,1.,band);
 float front=clamp(.48+p.z*.55,0.,1.);
 vec3 c=mix(tint,vec3(.94,.95,1.),.4+.58*light);
 if(seed.y>6.04)c=accent;
 color=vec4(c,(.13+.72*light)*(.2+.8*front));
 gl_Position=vec4(p.xy*(1.+p.z*.09),0.,1.);
 gl_PointSize=scale*(.72+light+front*.76);
}`;
const fragment = `
precision mediump float;
varying vec4 color;
void main(){gl_FragColor=vec4(color.rgb,color.a*(1.-smoothstep(.2,.5,length(gl_PointCoord-.5))));}`;
export const rates: Record<string, number> = {
  idle: 18,
  ready: 18,
  thinking: 42,
  executing: 48,
  listening: 60,
  speaking: 60,
  error: 10,
};
export function Orb({
  phase,
  density,
  reduced,
}: {
  phase: string;
  density: number;
  reduced: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const state = useRef(phase);
  state.current = phase;
  useEffect(() => {
    const el = canvas.current!;
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const gl = el.getContext("webgl", {
      alpha: true,
      antialias: false,
      powerPreference: "low-power",
    });
    if (!gl) {
      el.dataset.fallback = "true";
      return;
    }
    const program = gl.createProgram()!;
    for (const [kind, source] of [
      [gl.VERTEX_SHADER, vertex],
      [gl.FRAGMENT_SHADER, fragment],
    ] as const) {
      const shader = gl.createShader(kind)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
      gl.deleteShader(shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      gl.deleteProgram(program);
      el.dataset.fallback = "true";
      return;
    }
    gl.useProgram(program);
    const buffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    const points = new Float32Array(density * 2);
    for (let i = 0; i < density; i++) {
      points[2 * i] = 2 * ((0.754877666 * i + 0.5) % 1) - 1;
      points[2 * i + 1] = 6.283185 * ((0.569840291 * i + 0.5) % 1);
    }
    gl.bufferData(gl.ARRAY_BUFFER, points, gl.STATIC_DRAW);
    const id = gl.getAttribLocation(program, "seed");
    gl.enableVertexAttribArray(id);
    gl.vertexAttribPointer(id, 2, gl.FLOAT, false, 0, 0);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE);
    const u = (s: string) => gl.getUniformLocation(program, s);
    const clock = u("clock"),
      energy = u("energy"),
      scale = u("scale"),
      tint = u("tint"),
      accent = u("accent");
    let frame = 0,
      timer = 0,
      last = 0,
      time = 0,
      count = density,
      slow = 0,
      frames = 0,
      start = 0;
    function stop() {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    }
    const render = (now: number) => {
      if (document.hidden) return;
      const fps = rates[state.current] ?? 30;
      const dt = last ? now - last : 0;
      last = now;
      if (dt > 1800 / fps && ++slow >= 8) {
        count = Math.max(1200, Math.floor(count * 0.8));
        slow = 0;
      }
      if (!start) start = now;
      if (now - start >= 2000) {
        el.dataset.fps = ((1000 * frames) / (now - start)).toFixed(1);
        frames = 0;
        start = now;
      }
      frames++;
      const active = fps > 20;
      time += Math.min(dt, 100) * 0.001 * (active ? 2.5 : 1);
      gl.uniform1f(clock, time);
      gl.uniform1f(energy, active ? 1 : 0.15);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.drawArrays(gl.POINTS, 0, count);
      if (!reduced && !media.matches)
        timer = window.setTimeout(
          () => {
            frame = requestAnimationFrame(render);
          },
          Math.max(0, 1000 / fps - 9),
        );
    };
    const resize = () => {
      stop();
      last = 0;
      start = 0;
      frames = 0;
      if (document.hidden) return;
      const side = Math.min(920, Math.round(el.clientWidth * devicePixelRatio));
      el.width = el.height = side;
      gl.viewport(0, 0, side, side);
      gl.uniform1f(scale, Math.max(0.65, side / 375));
      const styles = getComputedStyle(el);
      const rgb = (key: string) =>
        styles
          .getPropertyValue(key)
          .trim()
          .slice(1)
          .match(/../g)!
          .map((s) => parseInt(s, 16) / 255);
      gl.uniform3fv(tint, rgb("--tone"));
      gl.uniform3fv(accent, rgb("--accent"));
      frame = requestAnimationFrame(render);
    };
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    document.addEventListener("visibilitychange", resize);
    media.addEventListener("change", resize);
    resize();
    return () => {
      stop();
      observer.disconnect();
      document.removeEventListener("visibilitychange", resize);
      media.removeEventListener("change", resize);
      gl.deleteBuffer(buffer);
      gl.deleteProgram(program);
    };
  }, [density, reduced, phase === "error"]);
  return (
    <div className={"orb " + phase} aria-label={"Assistant " + phase}>
      <canvas ref={canvas} />
    </div>
  );
}
