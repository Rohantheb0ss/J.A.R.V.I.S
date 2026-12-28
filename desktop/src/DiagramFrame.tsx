import { useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Minus, Square, X } from "lucide-react";
import "./DiagramFrame.css";

type FrameProps = {
  theme: number;
  reduced: boolean;
  visible?: boolean;
  title: string;
  kind: string;
  children: ReactNode;
};

export function DiagramFrame({theme, reduced, visible=true, title, kind, children}: FrameProps) {
  const [error, setError] = useState(false);
  function control(action: "drag" | "minimize" | "maximize" | "close") {
    setError(false);
    void invoke("diagram_control", { action }).catch(() => setError(true));
  }
  return <div className="drawing-frame" data-hidden={!visible} data-theme={theme} data-still={reduced}>
    <main className="diagram" data-theme={theme} data-still={reduced}>
      <div className="diagram-heading">
        <div className="diagram-drag" onMouseDown={event => {
          if (event.button === 0) control(event.detail === 2 ? "maximize" : "drag");
        }}>
          <small><i aria-hidden="true"/>J.A.R.V.I.S.<span>{kind}</span></small>
          <h1>{title}</h1>
        </div>
        <div className="diagram-buttons">
          <button title="Minimize" aria-label="Minimize explanation" onClick={()=>control("minimize")}><Minus/></button>
          <button title="Maximize or restore" aria-label="Maximize or restore explanation" onClick={()=>control("maximize")}><Square/></button>
          <button title="Close" aria-label="Close explanation" onClick={()=>control("close")}><X/></button>
        </div>
        {error && <small role="alert">Window control unavailable. Use Alt+F4 to close.</small>}
      </div>
      {children}
    </main>
    <svg className="drawing-edge" aria-hidden="true" width="100%" height="100%" fill="none">
      <defs>
        <linearGradient id="frame-light" x2="1" y2="1">
          <stop stopColor="white" stopOpacity=".65"/>
          <stop offset=".28" stopColor="var(--tone)" stopOpacity=".78"/>
          <stop offset=".53" stopColor="white" stopOpacity=".14"/>
          <stop offset=".8" stopColor="var(--tone)" stopOpacity=".48"/>
          <stop offset="1" stopColor="var(--accent)" stopOpacity=".62"/>
        </linearGradient>
      </defs>
      <rect className="glass-rim" rx="24" pathLength="1" stroke="url(#frame-light)"/>
      {!reduced && <>
        <rect className="edge-trace" rx="24" pathLength="1"/>
        <rect className="edge-trace opposite" rx="24" pathLength="1"/>
        <rect className="drawing-tip" rx="24" pathLength="1"/>
        <rect className="drawing-tip opposite" rx="24" pathLength="1"/>
      </>}
    </svg>
  </div>;
}

export function StepCount({index, total}: {index:number;total:number}) {
  return <small className="diagram-progress">
    <span aria-hidden="true">{Array.from({length:total},(_,i)=><i key={i} data-lit={i<=index}/>)}</span>
    {index+1} / {total}
  </small>;
}
