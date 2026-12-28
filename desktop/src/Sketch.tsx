import "./Sketch.css";
import type { CSSProperties } from "react";
import type { Diagram } from "./Diagram";

type Ink = "chalk" | "sky" | "mint" | "amber" | "coral" | "iris";
export type Mark = {
  kind: "line" | "curve" | "arrow" | "ellipse" | "area" | "label" | "sphere" | "rod" | "box" | "ellipsoid" | "cylinder" | "ring" | "lathe" | "extrude" | "loft" | "tube" | "mesh" | "target" | "formula" | "leaf" | "correct" | "choice" | "rationale" |
    "spin" | "orbit" | "pulse" | "slide" | "piston" | "link" | "right_triangle" | "circle_area" | "quadratic" | "graph";
  ink: Ink;
  xy: number[];
  text: string;
};

export const isMotion = (m:Mark) => ["spin","orbit","pulse","slide","piston","link"].includes(m.kind);

export const inks = {chalk:"#e1e7f0", sky:"#5fceff", mint:"#62edbf", amber:"#ffcc63", coral:"#ff866d", iris:"#bb9cff"};

// Only finite, bounded coordinates from the Rust tool reach the path builder.
function pathFor({kind, xy: p}: Mark) {
  const [x,y,rx,ry] = p;
  if (kind === "ellipse") {
    return `M${x-rx},${y}a${rx},${ry} 0 1 1 ${2*rx},0a${rx},${ry} 0 1 1 ${-2*rx},0Z`;
  }
  if (kind === "line" || kind === "area") return "M" + p.join(" ") + (kind === "area" ? "Z" : "");
  // Interpolate through the supplied points, with one-sided end tangents.
  let d = `M${x} ${y}`;
  for (let i = 2; i < p.length; i += 2) {
    const a = Math.max(i-4,0), b = Math.min(i+2,p.length-2);
    d += "C" + [p[i-2]+(p[i]-p[a])/6, p[i-1]+(p[i+1]-p[a+1])/6,
      p[i]-(p[b]-p[i-2])/6, p[i+1]-(p[b+1]-p[i-1])/6, p[i],p[i+1]].join(" ");
  }
  if (kind === "arrow") {
    const end = p.length-2;
    let prev = end-2;
    while (prev > 0 && p[prev] === p[end] && p[prev+1] === p[end+1]) prev -= 2;
    const angle = Math.atan2(p[end+1]-p[prev+1],p[end]-p[prev]);
    const wing = (a: number) => [p[end]-10*Math.cos(a),p[end+1]-10*Math.sin(a)];
    d += "L" + [...wing(angle-.48),p[end],p[end+1],...wing(angle+.48)].join(" ");
  }
  return d;
}

function strokeWeight({kind, xy:p}: Mark) {
  if (kind === "label") return 50;
  if (kind === "ellipse") return Math.min(360, Math.PI*(p[2]+p[3]));
  let length = 0;
  for (let i=2; i<p.length; i+=2) length += Math.hypot(p[i]-p[i-2],p[i+1]-p[i-1]);
  return Math.max(55,Math.min(460,length));
}

function Stroke({mark, timing}: {mark: Mark; timing: CSSProperties}) {
  const {kind, ink, xy, text} = mark;
  const color = inks[ink];
  if (kind === "label") {
    const half = text.length*4.3+6;
    return <text className="pen-label" style={timing} fill={color}
      x={Math.max(half,Math.min(660-half,xy[0]))} y={Math.max(12,Math.min(288,xy[1]))}
      textAnchor="middle" dominantBaseline="middle">{text}</text>;
  }
  const d = pathFor(mark);
  return <g style={timing} color={color}>
    {kind === "area" && <path className="pen-wash" d={d} fill="currentColor" opacity=".19"/>}
    <path className="pen-line" d={d} pathLength="1" stroke="currentColor"
      strokeWidth={kind === "area" ? 1 : kind === "arrow" ? 2.8 : 1.9}/>
    <circle className="pen-tip" r="3.3" fill="currentColor" style={{offsetPath:'path("'+d+'")'}}/>
  </g>;
}

export function Sketch({steps, index, playing, animate, highlight, fit=false}: {
  steps: Diagram["steps"]; index: number; playing: boolean; animate: boolean; highlight?: number; fit?: boolean;
}) {
  return <svg className="sketch" viewBox="0 0 660 300" preserveAspectRatio={fit?"none":"xMidYMid meet"} role="img" aria-label={steps[index].label}
    data-paused={!playing} strokeLinecap="round" strokeLinejoin="round">
    {steps.slice(0,index+1).map(({marks = [],label},stage) => {
      const weights = marks.map(strokeWeight);
      const total = weights.reduce((a,b) => a+b,0);
      const duration = Math.min(3400, total * 2.6);
      let offset = 0;
      return <g key={stage} data-highlighted={stage===highlight || undefined} className={stage === index && animate ? "tracing" : undefined}>
        <title>{label}</title>
        {marks.map((mark,i) => {
          const time = duration * weights[i] / total;
          const timing = {"--delay":offset+"ms","--duration":time+"ms"} as CSSProperties;
          offset += time;
          return <Stroke key={i} mark={mark} timing={timing}/>;
        })}
      </g>;
    })}
  </svg>;
}
