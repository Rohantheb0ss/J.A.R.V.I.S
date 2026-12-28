import { useLayoutEffect, useRef, useState } from "react";
import { Activity, BookOpen, Check, ChevronRight, Clock3, History, Search } from "lucide-react";
import type { Update } from "./App";
import "./Continuity.css";

type Task = Extract<Update, {kind: "task"}>;
export type Book = {
  session: number; profile:number; epoch:number; recall:boolean;
  page:number; filtered:boolean; message?:string; error?:string;
  rows:{id:number; kind:string; fact:string; time:number}[];
};

const procedures:Record<string,string> = {
  get_cpu_usage:"Sample processor usage.",
  get_memory_usage:"Read current memory usage.",
  get_storage_usage:"Check available storage on mounted drives.",
  analyze_storage:"Ask for the exact folder and inspect only authorized metadata.",
  summarize_folder:"Summarize verified folder evidence and any coverage limits.",
  calculate:"Calculate using only the requested inputs or verified earlier values.",
};

export function progress(task: Task) {
  const verified = task.steps.filter(s=>s.state==="verified").length;
  const count = task.steps.length;
  const paused = task.state==="completed" && task.steps.some(s=>s.state==="planned");
  const partial = task.steps.some(s=>s.partial);
  const complete = !task.error && task.state==="completed" && count>0 && verified===count && !partial;
  const status = paused ? "Paused" : task.steps.some(s=>s.state==="uncertain") ? "Uncertain · check before retrying"
    : task.steps.some(s=>s.state==="blocked") ? "Blocked"
    : partial && task.state==="completed" ? "Partial coverage"
    : task.state==="completed" && !complete ? (count ? "Incomplete" : "Response received")
    : task.state.replaceAll("_"," ");
  return { verified, count, paused, partial, complete, status };
}

export function TaskProgress({task}: {task:Task}) {
  const {verified,count,status}=progress(task);
  return <small className="run-state">{status}{count>0 && <> · {verified} of {count} verified</>}</small>;
}

// A completed provider turn alone is not a verified operation. Only animate
// a live run seen by this mounted card, never a historical snapshot.
export function TaskDetail({task,reduced}: {task:Task; reduced:boolean}) {
  const {complete:verified}=progress(task);
  const live=useRef(false);
  const [lap, setLap]=useState(false);
  useLayoutEffect(()=>{
    if (reduced) setLap(false);
    if (["running","queued","awaiting_approval"].includes(task.state)) live.current=true;
    else {
      if (!reduced && live.current && verified && task.steps.some(s=>!s.historical) && !document.hidden)
        setLap(true);
      live.current=false;
    }
  },[task,verified,reduced]);
  return <>
    <div className="line">
      <span className="task-signal" data-verified={verified}>
        {verified ? <Check/> : <Activity/>}
        {lap && verified && <svg viewBox="0 0 28 28" aria-hidden="true"
          className="finish-lap" onAnimationEnd={()=>setLap(false)}>
          <circle cx="14" cy="14" r="12" pathLength="100"/>
        </svg>}
      </span>
      <strong>{task.objective ?? "Delegated task"}</strong>
      <TaskProgress task={task}/>
    </div>
    {!!task.steps.length && <details className="run-details" open>
      <summary>Steps</summary>
      {task.steps.map((s,i)=>
        <div className="step" key={i} data-state={s.state}
          aria-current={s.state==="running" ? "step" : undefined}
          title={s.observed ? s.tool+" · "+new Date(s.observed).toLocaleString() : s.tool}>
          <span>{i+1}</span>{s.label}
          <small>{s.historical && "historical · "}{s.state}{s.partial && " · partial"}</small>
        </div>)}
    </details>}
  </>;
}

export function TaskActions({task,busy,notebookBlocked,learn,save,recover}:{
  task:Task;busy:boolean;notebookBlocked:boolean;learn:(text:string)=>void;save:()=>void;recover:()=>void;
}) {
  const {complete,count,paused,partial}=progress(task);
  if (!count) return null;
  const draft = task.steps.map(s=>procedures[s.tool]);
  return <>
    {partial && <p>Some records were unavailable. These results cover only the measured portion.</p>}
    <div className="skill-actions task-actions">
      {(paused || task.state==="failed" || task.state==="cancelled") &&
        <button disabled={busy} onClick={recover}><History/>Review checkpoint</button>}
      {complete && <>
        <button disabled={busy || notebookBlocked} title={notebookBlocked?"Finish pairing or turn off Public web to open the notebook":"Review a summary without file names or tool output"} onClick={save}><Check/>Save summary</button>
        {draft.every(line=>typeof line==="string") &&
          <button disabled={busy} onClick={()=>learn(["Use fresh observations for the requested checks.",...draft.map((line,i)=>(i+1)+". "+line),"Report verified results and anything still unknown."].join("\n"))}><BookOpen/>Save as skill</button>}
      </>}
    </div>
  </>;
}

export type CheckpointMode="off"|"save"|"pause";
export function TaskControls({filter,search,mode,change,disabled}:{filter:string;search:(s:string)=>void;mode:CheckpointMode;change:(v:CheckpointMode)=>void;disabled:boolean}) {
  return <div className="task-controls">
    <div className="run-tools">
      <label><Search/><input aria-label="Search recent tasks" placeholder="Search recent tasks" value={filter} onChange={e=>search(e.target.value)} /></label>
      <details className="run-choice">
        <summary><Clock3/>{mode==="off"?"Checkpoint off":mode==="save"?"Save progress":"Pause after step one"}</summary>
        <div>{(["off","save","pause"] as const).map((value,i)=><button type="button" disabled={disabled}
          key={value} aria-pressed={mode===value} onClick={e=>{change(value);e.currentTarget.closest("details")!.open=false;}}>
          {["Checkpoint off","Save progress","Pause after step one"][i]}</button>)}</div>
      </details>
    </div>
    {mode!=="off" && !disabled && <p>Next text request only. If it produces a supported read-only plan, Rust saves verified progress in the protected checkpoint slot. Existing checkpoints are never replaced.</p>}
  </div>;
}

export function Notebook({data,pairing,web,busy,request,summary,cancel}:{
  data?:Book;pairing:boolean;web:boolean;busy:boolean;request:(request:Record<string,unknown>)=>void;summary?:Task;cancel:()=>void;
}) {
  const [note,setNote]=useState("");
  const [query,setQuery]=useState("");
  const [remove,setRemove]=useState<number>();
  const session=data?.session;
  function search(page:number,q:string) {request({action:"search",query:q,page,session});}
  return <section className="notebook" id="notebook">
    <h3>Personal notebook</h3>
    {web ? <p>Turn off public web to open your notebook.</p> : pairing ? <p>Finish or cancel Chrome pairing to open the notebook.</p> : <>
      <p>Saved only on this PC, separately for each ChatGPT profile. No automatic recording. Avoid secrets and personal identifiers.</p>
      {data?.error && <p className="error" role="alert">{data.error}</p>}
      {!session || !data ? <button disabled={busy} onClick={()=>request({action:"open"})}>Open notebook</button> : <>
        <div className="line"><strong>Profile {data.profile} · {data.recall?"Recall on":"Local only"}</strong>
          <button disabled={busy} onClick={()=>request({action:"close"})}>Close notebook</button></div>
        <p>Recall sends matching notes to ChatGPT in text chat and Quick Ask for this session. With Chrome connected, ask for your notes separately. Recall runs without browser tools or tab content.</p>
        <button disabled={busy} onClick={()=>request({action:"recall",session,enabled:!data.recall})}>{data.recall?"Disable recall":"Enable recall"}</button>
        {summary && <section className="save-summary">
          <strong>Save these verified steps?</strong>
          <p>{summary.steps.map(s=>s.label).join(" · ")}</p>
          <p>Includes completion time and recovery status. Excludes your prompt, readings, file names and paths.</p>
          <div className="skill-actions"><button disabled={busy} onClick={()=>{request({action:"summary",task:summary.id,session});cancel();}}>Save to notebook</button>
            <button onClick={cancel}>Cancel save</button></div>
        </section>}
        {data.message && <p role="status">{data.message}</p>}
        <form className="run-tools" onSubmit={e=>{e.preventDefault();if(note.trim()){request({action:"save",note,session});setNote("");}}}>
          <input aria-label="New note" maxLength={480} placeholder="Add a fact or preference" autoComplete="off" value={note} onChange={e=>setNote(e.target.value)}/>
          <button disabled={busy||!note.trim()}>Save note</button>
        </form>
        <form className="run-tools" onSubmit={e=>{e.preventDefault();search(0,query);}}>
          <input aria-label="Search notebook" maxLength={300} placeholder="Search notes and saved tasks" value={query} onChange={e=>setQuery(e.target.value)}/>
          <button disabled={busy}>Find</button>
          {data.filtered && <button type="button" disabled={busy} onClick={()=>{setQuery("");search(0,"");}}>Show all</button>}
        </form>
        {!data.rows.length && <p>{data.filtered?"No matching entries.":"No entries on this page."}</p>}
        {data.rows.map(row=><div key={row.id} className="note-row">
          <div><small>{row.kind==="task"?"Verified task":"Your note"} · {new Date(row.time*1000).toLocaleString()}</small><p>{row.fact}</p></div>
          {remove===row.id ? <div className="skill-actions"><button disabled={busy} onClick={()=>{request({action:"forget",id:row.id,epoch:data.epoch,session});setRemove(undefined);}}>Confirm forget</button>
            <button onClick={()=>setRemove(undefined)}>Keep</button></div> :
            <button disabled={busy} onClick={()=>setRemove(row.id)}>Forget</button>}
        </div>)}
        {data.filtered ? <small>Up to 30 matches by relevance</small> : <div className="skill-actions">
          {data.page>0 && <button disabled={busy} onClick={()=>search(data.page-1,"")}>Newer</button>}
          {data.rows.length===10 && data.page<999 && <button disabled={busy} onClick={()=>search(data.page+1,"")}>Older <ChevronRight/></button>}
        </div>}
      </>}
    </>}
  </section>;
}
