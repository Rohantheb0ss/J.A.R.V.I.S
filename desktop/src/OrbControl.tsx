import { useLayoutEffect, useRef, useState } from "react";
import { GlassOrb } from "./GlassOrb";
import { OrbPulse } from "./OrbPulse";
import { CommandRim } from "./QuickAsk";
import "./OrbControl.css";

type Press = {
  id: number;
  pointer: number;
  x: number;
  y: number;
  timer: number;
  held: boolean;
  started: boolean;
};
let nextGesture = 0;

type Props = {
  disabled: boolean;
  canHold: boolean;
  voice?: string;
  problem: string;
  connect?: () => void;
  dispatch: (action: "hold_start" | "hold_finish" | "hold_cancel", id: number) => void;
  focus: () => void;
  press: (pressed: boolean) => void;
};

// A connection may outlive a press. Only a still-held pointer in Ready
// may start recording. A later pointer cannot finish this utterance.
export function OrbControl(props: Props) {
  const current = useRef(props);
  const gesture = useRef<Press | null>(null);
  const button = useRef<HTMLButtonElement>(null);

  function end(finish = false) {
    const g = gesture.current;
    if (!g) return;
    gesture.current = null;
    clearTimeout(g.timer);
    const p = current.current;
    p.press(false);
    if (g.started) p.dispatch(finish ? "hold_finish" : "hold_cancel", g.id);
    else if (finish && !g.held && !p.disabled) p.focus();
    if (button.current?.hasPointerCapture?.(g.pointer)) button.current.releasePointerCapture(g.pointer);
  }

  function begin() {
    const g = gesture.current;
    const p = current.current;
    // A draft hold delegates readiness and early-release cancellation to Dictation.
    if (!g?.held || g.started || p.disabled || document.hidden || (p.voice !== undefined && p.voice !== "ready")) return;
    g.started = true;
    p.dispatch("hold_start", g.id);
  }

  useLayoutEffect(() => {
    const prev = current.current;
    current.current = props;
    if (props.disabled || (props.problem && props.problem !== prev.problem) ||
        (props.voice !== prev.voice && !["connecting", "ready", "listening"].includes(props.voice ?? ""))) end();
    else if (props.voice === "ready") begin();
  });
  useLayoutEffect(() => {
    const cancel = () => end();
    const escape = (e: KeyboardEvent) => { if (e.key === "Escape") cancel(); };
    const hidden = () => { if (document.hidden) cancel(); };
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", escape);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      cancel();
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, []);

  return <button type="button" ref={button} className="orb-control"
    aria-label="Focus prompt" disabled={props.disabled}
    aria-description={props.canHold ? "Hold for Gemini Live. Audio streams to Google while listening. Release to finish or press Escape to cancel." : undefined}
    title={props.canHold ? "Click to type · Hold to talk · Audio goes to Gemini Live while listening" : "Click to type"}
    onPointerDown={e => {
      if (!e.isPrimary || e.button !== 0 || gesture.current || props.disabled || document.hidden) return;
      e.currentTarget.setPointerCapture?.(e.pointerId);
      props.press(true);
      const g: Press = { id: ++nextGesture, pointer:e.pointerId, x:e.clientX, y:e.clientY,
        held:false, started:false, timer:0 };
      gesture.current = g;
      if (props.canHold) g.timer = window.setTimeout(() => {
        const p = current.current;
        if (gesture.current !== g || p.disabled || !p.canHold || document.hidden) return;
        g.held = true;
        if (p.voice === "off") p.connect?.();
        else begin();
      }, 450);
    }}
    onPointerMove={e => {
      const g = gesture.current;
      if (g && g.pointer === e.pointerId && Math.hypot(g.x - e.clientX, g.y - e.clientY) > 18) end();
    }}
    onLostPointerCapture={e => { if (gesture.current?.pointer === e.pointerId) end(); }}
    onPointerCancel={e => { if (gesture.current?.pointer === e.pointerId) end(); }}
    onPointerUp={e => { if (gesture.current?.pointer === e.pointerId) end(true); }}
    onContextMenu={e => e.preventDefault()}
    onClick={e => { if (!e.detail && !gesture.current) props.focus(); }}
  />;
}

const scenes = ["Idle", "Hover", "Press", "Listening", "Thinking", "Speaking", "Approval", "Prompt pulse"];
export function OrbDemo({ reduced, close }: { reduced: boolean; close: () => void }) {
  const [scene, select] = useState("Idle");
  const [pulse, play] = useState(0);
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => { dialog.current?.showModal(); }, []);
  const phase = ["Hover", "Press", "Prompt pulse"].includes(scene) ? "idle" : scene.toLowerCase();
  return <dialog ref={dialog} className="orb-demo" aria-labelledby="orb-preview" onCancel={close}>
    <div className="line"><h3 id="orb-preview">Orb preview</h3><div className="spacer"/><button onClick={close}>Done</button></div>
    <p>Simulated states and audio levels. No microphone or network access.</p>
    <div className="orb-stage">
      <div className="welcome">
        <GlassOrb phase={phase} quiet cinematic reduced={reduced}
          level={{current: 0.52}} hover={scene === "Hover"} pressed={scene === "Press"} pulse={pulse}/>
      </div>
      <div className="command" data-reduced={reduced}><CommandRim/>{scene} · demo</div>
      {!!pulse && !reduced && scene === "Prompt pulse" && <OrbPulse key={pulse} sequence={pulse}/>}
    </div>
    <div className="orb-scenes">{scenes.map(name =>
      <button key={name} aria-pressed={scene === name} onClick={() => {
        select(name);
        if (name === "Prompt pulse") play(n => n + 1);
      }}>{name}</button>)}</div>
  </dialog>;
}
