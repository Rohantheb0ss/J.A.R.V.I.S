import { DiagramFrame, StepCount } from "./DiagramFrame";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { ArrowLeft, ArrowRight, Pause, Play, RotateCcw } from "lucide-react";
import type { Diagram } from "./Diagram";
import { inks, Sketch, type Mark } from "./Sketch";
import { MathView } from "./MathView";
import { Branches, type Branch } from "./LessonMap";
import { FollowUp, useNarration } from "./LessonTools";
import "./Lesson.css";

const ModelScene = lazy(()=>import("./ModelScene"));

function Molecule({marks, spin, speed}: {marks: Mark[]; spin: boolean; speed:number}) {
  const [angle, rotate] = useState([.09, -.27]);
  const held = useRef<number | null>(null);
  useEffect(() => {
    if (!spin) return;
    let frame = 0, last = 0;
    function tick(now: number) {
      if (now-last >= 32) {
        const delta = Math.min(now-last, 65);
        if (held.current === null) rotate(([x,y]) => [x + delta*.00046*speed,y]);
        last = now;
      }
      frame = requestAnimationFrame(tick);
    }
    const sync = () => {
      cancelAnimationFrame(frame);
      if (!document.hidden) frame = requestAnimationFrame(tick);
    };
    sync();
    document.addEventListener("visibilitychange",sync);
    return () => {cancelAnimationFrame(frame); document.removeEventListener("visibilitychange",sync);};
  },[spin,speed]);
  const [yaw,pitch] = angle;
  const bound = Math.max(1,...marks.flatMap(({xy:p}) => [
    Math.hypot(p[0],p[1],p[2]) + (p.length===4?p[3]:0),
    p.length===6 ? Math.hypot(p[3],p[4],p[5]) : 0,
  ]));
  function project([x,y,z]: number[]) {
    const u = x*Math.cos(yaw) + z*Math.sin(yaw);
    const v = z*Math.cos(yaw) - x*Math.sin(yaw);
    const depth = y*Math.sin(pitch) + v*Math.cos(pitch);
    const scale = 133/(bound-depth*.21);
    return {x:330+u*scale,y:150+(y*Math.cos(pitch)-v*Math.sin(pitch))*scale,depth,scale};
  }
  // End bonds at the surface of each attached sphere, not through its centre.
  function inset(p:number[],q:number[]) {
    const sphere=marks.find(m=>m.kind==="sphere" && p.every((v,i)=>v===m.xy[i]));
    if(!sphere) return p;
    const delta=q.map((v,i)=>v-p[i]);
    const t=Math.min(.48,sphere.xy[3]/Math.hypot(...delta));
    return p.map((v,i)=>v+t*delta[i]);
  }
  const parts = marks.map(({ink,kind,xy},i) => {
    const a=project(xy);
    if (kind==="sphere") return {z:a.depth,shape:
      <circle key={i} cx={a.x} cy={a.y} r={xy[3]*a.scale} fill={"url(#ball-"+ink+")"}/>};
    const start=xy.slice(0,3),end=xy.slice(3);
    const from=project(inset(start,end)), b=project(inset(end,start));
    return {z:(from.depth+b.depth)/2,shape:
      <line key={i} x1={from.x} y1={from.y} x2={b.x} y2={b.y} stroke={inks[ink]} strokeWidth={7} strokeLinecap="round"/>};
  });
  return <svg className="solid-model" viewBox="0 0 660 300" tabIndex={0}
    aria-label="3D model. Drag or use arrow keys to rotate."
    onKeyDown={e=>{
      if (!e.key.startsWith("Arrow")) return;
      e.preventDefault();
      rotate(([x,y])=>[x+(e.key==="ArrowLeft"?-.15:e.key==="ArrowRight" ? .15 : 0),
        y+(e.key==="ArrowUp"?-.15:e.key==="ArrowDown" ? .15 : 0)]);
    }}
    onPointerDown={e=>{held.current=e.pointerId;e.currentTarget.setPointerCapture(e.pointerId);}}
    onPointerMove={e=>{
      if (held.current!==e.pointerId) return;
      const dx=e.movementX,dy=e.movementY;
      rotate(([x,y])=>[x+dx*.012,y-dy*.012]);
    }}
    onLostPointerCapture={()=>held.current=null}>
    <defs>{Object.entries(inks).map(([key,color])=>
      <radialGradient key={key} id={"ball-"+key} cx="33%" cy="25%" r="77%">
        <stop stopColor="#fff"/><stop offset=".34" stopColor={color}/>
        <stop offset=".92" stopColor={"color-mix(in srgb,"+color+" 33%,#101324)"}/><stop offset="1" stopColor={color}/>
      </radialGradient>)}</defs>
    <ellipse cx="330" cy="150" rx="210" ry="68" fill="none" stroke="#ffffff20" strokeDasharray="4 7"/>
    {parts.sort((a,b)=>a.z-b.z).map(p=>p.shape)}
  </svg>;
}

const labels={model:"3D model",math:"Geometry",guide:"Practice tutorial",mindmap:"Mind map",quiz:"Quiz"};

function quizChoices(marks:Mark[]) {
  const options=marks.filter(m=>m.kind==="correct" || m.kind==="choice");
  return {options,correct:options.find(m=>m.kind==="correct")?.text,
    rationale:marks.find(m=>m.kind==="rationale")?.text};
}

type Props={diagram:Diagram;theme:number;reduced:boolean;initial?:Branch;remember?:(branch:Branch)=>void;back?:()=>void};
export function Lesson({diagram,theme,reduced,initial,remember,back}:Props) {
  const {layout,title,steps}=diagram;
  const [branch,setBranch]=useState<Branch>(initial??{index:0});
  const {index,leaf}=branch;
  const [spin,setSpin]=useState(!reduced);
  useEffect(()=>{if(reduced)setSpin(false);},[reduced]);
  const [paused,setPaused]=useState(false);
  const [speed,setSpeed]=useState(1);
  const [revision,reset]=useState(0);
  const [part,setPart]=useState("");
  const [mathCaption,caption]=useState("");
  const model=layout==="model", map=layout==="mindmap";
  const [interactive, setInteractive] = useState(false);
  const detailed = model && (interactive || steps.some(s=>s.marks?.some(m=>m.text || (m.kind!=="sphere" && m.kind!=="rod"))));
  const [answers,answer]=useState<number[]>([]);
  const [done,finish]=useState(false);
  const current=steps[index],marks=current.marks ?? [];
  const guide=layout==="guide", quiz=layout==="quiz", last=index===steps.length-1;
  const answered=answers[index]!==undefined;
  const {options,correct,rationale}=quizChoices(marks);
  const missed=quiz ? steps.flatMap((s,i)=>{
    if(answers[i]===undefined) return [];
    const q=quizChoices(s.marks??[]);
    return q.options[answers[i]].kind==="correct" ? [] :
      [{label:s.label,question:s.caption,choice:q.options[answers[i]].text,correct:q.correct,rationale:q.rationale}];
  }) : [];
  const score=(answers.length-missed.length)+" / "+steps.length+" correct";
  const feedback=answered ? (options[answers[index]].kind==="correct"?"Correct.":"Answer · "+correct+".")+
    (rationale?" "+rationale:"") : "Choose one answer.";
  const target=marks.find(m=>m.kind==="target");
  function choose(b:Branch) {
    setPart("");setBranch(b);
    if(map) remember?.(b);
  }
  const next=()=>last?finish(true):choose({index:index+1});
  function again() {
    answer([]);choose({index:0});finish(false);
    reset(v=>v+1);setPaused(false);setSpin(!reduced);
  }
  const drawing=guide ? marks.filter(m=>m.kind!=="target") : [];
  const selected=part || (leaf===undefined?"":marks[leaf]?.text);
  const focus=(part && steps.slice(0,index+1).find(s=>s.marks?.some(m=>m.text===part || (!m.text && s.label===part)))) || current;
  const heading=focus.label+(selected && selected!==focus.label?" / "+selected:"");
  const body=layout==="math" && mathCaption ? mathCaption : focus.caption;
  const review=done && quiz;
  const weak=review && missed.length>0;
  const topic=review ? title+". "+score+". "+missed.map(m=>m.label+" — "+m.question+" (chose "+m.choice+", expected "+m.correct+")").join(". ") :
    title+" / "+heading+". "+body;
  const speech=review ? score+". "+missed.map(m=>m.label+". "+(m.rationale || m.correct)).join(" ") :
    quiz ? (answered?feedback:body) : done ? "Tutorial complete." : heading+". "+body;
  const narration=useNarration(speech,!paused,undefined,revision);
  const moving=spin && narration.visible;
  return <DiagramFrame theme={theme} reduced={reduced} visible={narration.visible} title={title} kind={labels[layout as keyof typeof labels]}>
    <section className="lesson-scene">
      {detailed && <Suspense fallback={<p>Building 3D model…</p>}>
        <ModelScene key={revision} diagram={diagram} index={index} spin={moving} speed={speed} onPart={setPart}
          reduced={reduced} visible={narration.visible}/>
      </Suspense>}
      {model && !detailed && <Molecule key={revision} marks={steps.slice(0,index+1).flatMap(s=>s.marks??[])} spin={moving} speed={speed}/>}
      {map && <Branches diagram={diagram} branch={branch} choose={choose}/>}
      {layout==="math" && <MathView key={revision} diagram={diagram} index={index} reduced={reduced} onCaption={caption}/>}
      {guide && target && <div className="lesson-guide">
        <Sketch key={index} steps={[{...current,marks:drawing}]} index={0} playing={narration.visible} animate={!reduced}/>
        {!done && <button aria-label={"Select "+current.label} style={{
          left:target.xy[0]/6.6+"%",top:target.xy[1]/3+"%",width:target.xy[2]/3.3+"%",height:target.xy[3]/1.5+"%",
          color:inks[target.ink]}} onClick={next}/>}
      </div>}
      {quiz && !done && <div className="questions">
        <strong>{current.caption}</strong>
        {options.map((m,i)=><button key={i} disabled={answered}
          data-answer={!answered?"":m.kind==="correct"?"right":i===answers[index]?"wrong":""}
          onClick={()=>answer(prev=>prev.length===index?[...prev,i]:prev)}>{m.text}</button>)}
      </div>}
      {review && <div className="questions">
        <strong>{weak?"Topics to revisit":"All answers correct"}</strong>
        {missed.map((m,i)=><article key={i} className="missed-topic">
          <b>{m.label}</b><div><s>{m.choice}</s> → {m.correct}</div>
          {m.rationale && <div>{m.rationale}</div>}
        </article>)}
      </div>}
    </section>
    <section className="diagram-notes" aria-live="polite">
      <strong>{review?score:done?"Tutorial complete":heading}</strong>
      {model && <small className="illustrative">Illustrative model</small>}
      {!done && <p>{quiz?feedback+" "+score:body}</p>}
      {(!quiz || done) && <FollowUp key={topic} topic={topic} missed={weak}/>}
    </section>
    <div className="diagram-controls">
      {!quiz && !done && <button aria-label="Previous step" disabled={!index} onClick={()=>choose({index:index-1})}><ArrowLeft/></button>}
      <StepCount index={index} total={steps.length}/>
      {back && <button onClick={back}>Back to map</button>}
      {narration.button(()=>setPaused(false))}
      {model && <>
        {!detailed && <button onClick={()=>setInteractive(true)}>Open 3D viewer</button>}
        <select aria-label="Animation speed" value={speed} onChange={e=>setSpeed(Number(e.target.value))}>
          {[.25,.5,1,1.5,2].map(s=><option key={s} value={s}>{s}×</option>)}
        </select>
        <button onClick={()=>{setPaused(spin);setSpin(!spin);}}>{spin?<Pause/>:<Play/>}{spin?"Pause":detailed?"Play":"Rotate"}</button>
        <button onClick={()=>{again();narration.stop();setSpin(false);setPaused(true);}}>Stop</button>
      </>}
      {(model || done || (last && !guide && !quiz)) && <button onClick={again}><RotateCcw/>Restart</button>}
      {!done && !guide && (!last || quiz) && <button className="primary" onClick={next} disabled={quiz && !answered}>
        {last?"Review":"Next"}<ArrowRight/></button>}
    </div>
  </DiagramFrame>;
}
