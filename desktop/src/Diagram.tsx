import { displayOptions, useOverlayDisplay } from "./lib/display";
import { DiagramFrame, StepCount } from "./DiagramFrame";
import { useEffect, useRef, useState } from "react";
import { FollowUp, useNarration } from "./LessonTools";
import type { Branch } from "./LessonMap";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowLeft, ArrowRight, Pause, Play, RotateCcw } from "lucide-react";
import { Sketch, type Mark } from "./Sketch";
import waterCycle from "./water-cycle.json";
import "./Diagram.css";
import { Lesson } from "./Lesson";

export type Diagram = {
  title: string;
  layout: "sketch" | "flow" | "cycle" | "model" | "math" | "quiz" | "mindmap" | "guide";
  steps: {label: string; caption: string; marks?: Mark[]}[];
};

export const sampleDiagram = waterCycle as Diagram;

export function DiagramWindow() {
  const [picture, setPicture] = useState<{diagram: Diagram; id: number}>();
  // One in-memory return point while the explanation window stays open.
  const map = useRef<{diagram:Diagram;branch:Branch} | null>(null);
  const [error, setError] = useState(false);
  useEffect(() => {
    let active = true;
    async function load() {
      const diagram = await invoke<Diagram | null>("take_diagram");
      if (active && diagram) {
        if (diagram.layout==="mindmap") map.current={diagram,branch:{index:0}};
        setError(false);
        setPicture(prev => ({diagram, id: (prev?.id ?? 0) + 1}));
      }
    }
    const refresh = () => void load().catch(() => setError(true));
    const stop = listen("diagram-changed", refresh);
    void stop.then(refresh).catch(() => setError(true));
    return () => { active = false; void stop.then(fn => fn()).catch(() => {}); };
  }, []);
  if (error) return <DiagramFrame {...displayOptions()} kind="Drawing" title="Diagram unavailable">
    <p role="alert">Reopen it from the conversation.</p>
  </DiagramFrame>;
  if (!picture) return null;
  const previous = map.current;
  const back = previous && picture.diagram.layout !== "mindmap" ?
    ()=>setPicture({diagram:previous.diagram,id:picture.id+1}) : undefined;
  return <Illustration key={picture.id} diagram={picture.diagram} back={back}
    initial={previous?.diagram===picture.diagram ? previous.branch : undefined}
    remember={branch=>{map.current={diagram:picture.diagram,branch};}}/>;
}

function placement(count: number, cycle: boolean) {
  const columns = count > 3 ? Math.ceil(count / 2) : count;
  return Array.from({length: count}, (_, i) => {
    if (cycle) {
      const angle = Math.PI * (2 * i / count - (count === 2 ? 1 : .5));
      return {x: 330 + 223 * Math.cos(angle), y: 150 + 98 * Math.sin(angle)};
    }
    const col = i < columns ? i : columns * 2 - i - 1;
    return {x: 330 + (col - (columns - 1) / 2) * (columns === 2 ? 320 : 223),
      y: count <= 3 ? 150 : i < columns ? 74 : 226};
  });
}

type Navigation = {initial?:Branch;remember?:(branch:Branch)=>void;back?:()=>void};
export function Illustration({diagram,...nav}: {diagram: Diagram} & Navigation) {
  const display = useOverlayDisplay();
  if (["model","math","quiz","mindmap","guide"].includes(diagram.layout)) {
    return <Lesson diagram={diagram} {...display} {...nav}/>;
  }
  return <Stages diagram={diagram} back={nav.back} {...display}/>;
}

function Stages({diagram,back,theme,reduced}: {diagram: Diagram;theme:number;reduced:boolean} & Navigation) {
  const {steps, layout, title} = diagram;
  const [hover,setHover] = useState<number>();
  const [focus,setFocus] = useState<number>();
  const highlight = hover ?? focus;
  const highlightEvents = (i:number) => ({
    onMouseEnter: () => setHover(i), onMouseLeave: () => setHover(undefined),
    onFocus: () => setFocus(i), onBlur: () => setFocus(undefined),
  });
  const [index,setIndex] = useState(0);
  const [playing,setPlaying] = useState(!reduced);

  const current = steps[index];
  const last = index === steps.length - 1;
  const [trace,setTrace] = useState(!reduced);
  useEffect(() => {
    if (reduced) { setPlaying(false); setTrace(false); }
  }, [reduced]);
  const sketch = layout === "sketch";
  const cycle = layout === "cycle";
  const nodes = placement(steps.length, cycle);
  function select(i: number) {
    setPlaying(false);
    setTrace(false);
    setIndex(i);
  }
  function advance() {
    if(last) {setTrace(false);setPlaying(false);}
    else setIndex(index+1);
  }
  const narration=useNarration(current.label+". "+current.caption,playing,advance,index);
  useEffect(() => {
    if (!playing || narration.read || !narration.visible) return;
    const timer = window.setTimeout(advance, Math.max(4100, current.caption.length * 54));
    return () => window.clearTimeout(timer);
  }, [index, current, last, playing, narration.read, narration.visible]);
  const action = playing ? "Pause" : last ? "Replay" : "Play";
  return <DiagramFrame theme={theme} reduced={reduced} visible={narration.visible} title={title} kind={sketch ? "Sketch" : cycle ? "Cycle" : "Process"}>
    <section className="diagram-field" aria-label="Diagram">
      {sketch ? <Sketch steps={steps} index={index} highlight={highlight} playing={playing && narration.visible} animate={trace && !reduced}/> : <>
      <svg viewBox="0 0 660 300" preserveAspectRatio="none" aria-hidden="true">
        {nodes.map(({x,y},i) => {
          if (!cycle && i === nodes.length - 1) return null;
          const next = nodes[(i+1) % nodes.length];
          const d = "M" + x + " " + y + (cycle ? " A223 98 0 0 1 " : " L") + next.x + " " + next.y;
          return <g key={i} data-highlighted={highlight===i || undefined}>
            <path d={d} stroke="#44454e" strokeDasharray="4 5"/>
            {i <= index && <path className="diagram-stroke" style={{animationPlayState:playing && narration.visible ? "running":"paused"}} d={d} pathLength="1" stroke={index === i ? "var(--accent)" : "var(--tone)"}/>}
          </g>;
        })}
      </svg>
      {nodes.map(({x,y},i) =>
        <button key={i} {...highlightEvents(i)} style={{left: x/6.6+"%", top: y/3+"%"}}
          aria-current={index === i ? "step" : undefined} onClick={() => select(i)}>
          <span>0{i+1}</span>{steps[i].label}
        </button>)}
      </>}
    </section>
    <section className="diagram-notes" aria-live="polite">
      {sketch ? <div className="sketch-steps">
        {steps.map(({label},i) => <button key={i} {...highlightEvents(i)} aria-current={index === i ? "step" : undefined}
          onClick={() => select(i)}>{index === i ? <strong>{label}</strong> : label}</button>)}
      </div> : <strong>{current.label}</strong>}
      <p>{current.caption}</p>
      <FollowUp key={index} topic={title+" / "+current.label+". "+current.caption}/>
    </section>
    <div className="diagram-controls">
      <button aria-label="Previous step" disabled={index === 0} onClick={() => select(index-1)}><ArrowLeft/></button>
      <button className="primary" onClick={() => {
        if (!playing && last) setIndex(0);
        if (!playing) setTrace(true);
        setPlaying(!playing);
      }}>{playing ? <Pause/> : last ? <RotateCcw/> : <Play/>}{action}</button>
      <button aria-label="Stop playback" title="Stop playback" onClick={()=>{narration.stop();select(0);}}>Stop</button>
      <button aria-label="Next step" disabled={last} onClick={() => select(index+1)}><ArrowRight/></button>
      <StepCount index={index} total={steps.length}/>
      {narration.button(()=>{setTrace(true);setPlaying(true);})}
      {back && <button onClick={back}>Back to map</button>}
    </div>
  </DiagramFrame>;
}
