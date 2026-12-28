import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ReleaseApproval } from "./ReleaseApproval";
import { Check, CircleAlert, CircleDashed } from "lucide-react";
import { TaskDetail } from "./Continuity";
import { QuickAskPreview } from "./QuickAsk";
import { Chat } from "./Chat";
import { ClassInterval } from "./Timetable";

type Connection = "idle" | "connecting" | "connected" | "failed";
export function ConnectionState({state}: {state: Connection}) {
  if(state==="idle") return null;
  const Icon=state==="connected" ? Check : state==="failed" ? CircleAlert : CircleDashed;
  return <Icon key={state} className="link-state" data-state={state} aria-hidden="true"/>;
}

export function DecisionActions({decide, approve, simulated=false, desktop, scope, denyRef}:{
  desktop?:boolean; scope?:string; denyRef?:React.Ref<HTMLButtonElement>;
  decide:(allow:boolean)=>void; approve:string; simulated?:boolean;
}) {
  return <footer>
    {scope && <small>{scope}</small>}
    <button type="button" ref={denyRef} autoFocus={!simulated && !denyRef} onClick={()=>decide(false)}>{simulated?"Simulate denial":"Deny"}</button>
    {desktop ? <ReleaseApproval label={approve} approve={()=>decide(true)}/> :
      <button type="button" className="primary" onClick={()=>decide(true)}>{approve}</button>}
  </footer>;
}

function SampleStream({reduced}:{reduced:boolean}) {
  const [lines,setLines]=useState(18);
  const seen=useRef(0);
  useEffect(()=>{
    if(lines>=55) return;
    let timer:number;
    const schedule=()=>{
      window.clearTimeout(timer);
      if(!document.hidden) timer=window.setTimeout(()=>setLines(n=>n+1),185);
    };
    schedule();
    document.addEventListener("visibilitychange",schedule);
    return ()=>{
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange",schedule);
    };
  },[lines]);
  return <>
    <p>Scroll up while the answer grows, then jump back to the latest line.</p>
    <div className="preview-scroll">
      <Chat messages={[]} streamId={1} seen={seen} reduced={reduced} disabled
        reuseImage={()=>{}} showDiagram={()=>{}}
        stream={Array.from({length:lines},(_,i)=> (i+1)+". Telescope exposure · "+(i+1)*3+" seconds").join("\n")}/>
    </div>
    <button onClick={()=>setLines(18)}>Replay stream</button>
  </>;
}

function SampleTask({reduced}:{reduced:boolean}) {
  const [state, set]=useState("running");
  const finished=state==="completed";
  const row={label:"Read memory",state:"verified",tool:"get_memory_usage",historical:false};
  return <section className="task">
    <TaskDetail reduced={reduced} task={{id:"demo",kind:"task",objective:"Resource readings",state,steps:[
      row,{...row,tool:"get_cpu_usage",label:"Read processor usage",state:finished?"verified":state}
    ]}}/>
    <p>{finished ? "Example readings · 8 GiB free, 12% CPU" : "Example readings · 8 GiB free"}</p>
    {state==="running" ? <>
      <button onClick={()=>set("completed")}>Finish example</button>
      <button onClick={()=>set("cancelled")}>Cancel example</button>
    </> : <button onClick={()=>set("running")}>Restart example</button>}
  </section>;
}

function SampleReview() {
  const [answer,set]=useState("");
  return <div className="sample-approval">
    {answer ? <>
      <p role="status">{answer}</p>
      <button onClick={()=>set("")}>Show example again</button>
    </> : <>
      <h3>Review folder access</h3>
      <p>Example folder · file sizes only · one task</p>
      <DecisionActions simulated approve="Simulate approval"
        decide={ok=>set(ok?"Example approved · no operation executed":"Example denied")}/>
    </>}
  </div>;
}

function SampleSchedule() {
  const [start,set]=useState("09:00");
  return <section className="timetable-row">
    <h3>Physics Lab · Room 204</h3>
    <label>Start <input type="time" value={start} onChange={e=>set(e.target.value)}/></label>
    <p>Example meeting from 09:00 to 10:00. Try moving the class to 10:00.</p>
    <ClassInterval row={{day:2,start,end:"11:00"}} zone="Asia/Dubai"
      finding={start && start<"10:00"?"Overlap with example meeting":null}/>
    {(!start || start>="11:00") && <small>Choose a time before 11:00.</small>}
  </section>;
}

function SampleConnection() {
  const [state,set]=useState<Connection>("idle");
  return <>
    <p role="status"><ConnectionState state={state}/>{{
      idle:"Offline example", connecting:"Connecting…", failed:"Example connection failed", connected:"Example connected"
    }[state]}</p>
    {state==="connecting" ? <>
      <button onClick={()=>set("failed")}>Simulate failure</button>
      <button onClick={()=>set("connected")}>Simulate success</button>
    </> : <button onClick={()=>set("connecting")}>Simulate connection</button>}
  </>;
}

const scenes=["Quick Ask","Streaming","Tasks demo","Approval","Connection","Timetable"] as const;
export function InteractionDemo({reduced,close}:{reduced:boolean;close:()=>void}) {
  const [scene,set]=useState<typeof scenes[number]>("Quick Ask");
  const dialog=useRef<HTMLDialogElement>(null);
  useLayoutEffect(()=>{dialog.current?.showModal();},[]);
  return <dialog className="interaction-demo" ref={dialog} aria-labelledby="demo-title"
    onCancel={e=>{e.preventDefault();close();}}>
    <div className="line"><h3 id="demo-title">Interaction preview</h3>
      <div className="spacer"/><button onClick={close}>Done</button></div>
    <p>Simulated locally. No account, microphone or permission changes.</p>
    <div className="orb-scenes">{scenes.map(name=>
      <button key={name} aria-pressed={name===scene} onClick={()=>set(name)}>{name}</button>)}</div>
    <div className="demo-surface">
      {scene==="Quick Ask" && <QuickAskPreview reduced={reduced}/>}
      {scene==="Streaming" && <SampleStream reduced={reduced}/>}
      {scene==="Tasks demo" && <SampleTask reduced={reduced}/>}
      {scene==="Approval" && <SampleReview/>}
      {scene==="Connection" && <SampleConnection/>}
      {scene==="Timetable" && <SampleSchedule/>}
    </div>
  </dialog>;
}
