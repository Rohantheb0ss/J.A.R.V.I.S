import { useState } from "react";
import { Clock3 } from "lucide-react";
import "./Schedules.css";

type Workflow = {name:string;revision:number};
type Schedule = {
  id:number; version:number;
  target:{ Reminder:string } | { Workflow:Workflow };
  trigger:{ Once:number } | { Interval:number } | { Wall:{minute:number;weekday:number|null;zone:string} };
  next:number|null; authorized_until:number|null; last:number|null; last_result:string;
};
export type Editor = {
  entries:Schedule[]; fixed:Workflow[]; running:boolean;
  review:null|{token:string;entry:Schedule;actions:string[]};
};
type Send = (command:Record<string,unknown>)=>void;
const days=["Sunday","Monday","Tuesday","Wednesday","Thursday","Friday","Saturday"];
const key=({id,version}:Schedule)=>({id,version});
const two=(n:number)=>String(n).padStart(2,"0");
const clock=(m:number)=>two(Math.floor(m/60))+":"+two(m%60);
const date=(seconds:number)=>new Date(seconds*1000).toLocaleString(undefined,{dateStyle:"medium",timeStyle:"long"});

function Details({entry:s}:{entry:Schedule}) {
  const t=s.trigger;
  const name="Reminder" in s.target?s.target.Reminder:s.target.Workflow.name+" · revision "+s.target.Workflow.revision;
  return <>
    <strong>{name}</strong>
    <p>{"Once" in t?"Once · "+date(t.Once):"Interval" in t?"Every "+t.Interval/60+" min":
      (t.Wall.weekday===null?"Daily":days[t.Wall.weekday])+" at "+clock(t.Wall.minute)+" · "+t.Wall.zone}</p>
    {s.next && s.authorized_until && <p>Next {date(s.next)} · Authorization ends {date(s.authorized_until)}</p>}
  </>;
}

function Draft({entry,fixed,save,cancel}:{entry?:Schedule;fixed:Workflow[];save:Send;cancel:()=>void}) {
  const t=entry?.trigger;
  const w=t && "Wall" in t?t.Wall:undefined;
  const [frequency,setFrequency]=useState(t&&"Interval" in t?"interval":w?"wall":"once");
  const [target,setTarget]=useState(entry && "Workflow" in entry.target?entry.target.Workflow.name:"");
  const [error,setError]=useState("");
  const start=t&&"Once" in t?new Date(t.Once*1000):null;
  const local=start?new Date(start.getTime()-start.getTimezoneOffset()*60000).toISOString().slice(0,16):"";
  return <form className="routine-draft" onSubmit={e=>{
    e.preventDefault();
    const form=new FormData(e.currentTarget);
    const field=(k:string)=>String(form.get(k)??"");
    const workflow=fixed.find(f=>f.name===target);
    if(target && !workflow){setError("Choose a current workflow.");return;}
    let when;
    if(frequency==="once"){
      const value=field("at"), at=new Date(value);
      if(!Number.isFinite(at.getTime()) || new Date(at.getTime()-at.getTimezoneOffset()*60000).toISOString().slice(0,16)!==value){
        setError("Choose a valid local time.");return;
      }
      when={kind:"once",utc:at.toISOString().replace(".000Z","Z")};
    }else if(frequency==="interval"){
      when={kind:"interval",minutes:Number(field("minutes"))};
    }else{
      when={kind:"wall",time:field("time"),weekday:field("day")===""?null:Number(field("day"))};
    }
    save({operation:"save",edit:entry?key(entry):null,when,what:workflow?{kind:"workflow",...workflow}:{kind:"reminder",message:field("message").trim()}});
  }}>
    <label>Task<select value={target} onChange={e=>setTarget(e.target.value)}>
      <option value="">Local reminder</option>
      {fixed.map(f=><option key={f.name} value={f.name}>{f.name} · v{f.revision}</option>)}
    </select></label>
    {!target&&<label>Reminder<input name="message" required maxLength={768} placeholder="Take a short break"
      defaultValue={entry && "Reminder" in entry.target?entry.target.Reminder:""}/></label>}
    <div className="run-tools">
      <label>Repeat<select value={frequency} onChange={e=>setFrequency(e.target.value)}>
        <option value="once">Once</option><option value="interval">At intervals</option><option value="wall">Daily or weekly</option>
      </select></label>
      {frequency==="once"?<label>Local time<input name="at" type="datetime-local" required defaultValue={local}/></label>:
        frequency==="interval"?<label>Minutes<input type="number" required name="minutes" min={1} max={10080} defaultValue={t&&"Interval" in t?t.Interval/60:30}/></label>:
        <><label>Day<select name="day" defaultValue={w?.weekday??""}><option value="">Every day</option>
          {days.map((day,i)=><option key={day} value={i}>{day}</option>)}</select></label>
          <label>Local time<input type="time" required name="time" defaultValue={w?clock(w.minute):"09:00"}/></label></>}
    </div>
    <small>Stored on this PC. Leave out sensitive details. Saving an edit cancels the previous approval.</small>
    {error && <p role="alert">{error}</p>}
    <div className="skill-actions"><button className="primary">Save disabled</button><button type="button" onClick={cancel}>Cancel edit</button></div>
  </form>;
}

export function Schedules({editor,busy,send}:{editor:Editor;busy:boolean;send:Send}) {
  const [edit,setEdit]=useState<Schedule|"new">();
  const [duration,setDuration]=useState("7");
  const {entries,running,review}=editor;
  return <fieldset className="routines" disabled={busy}>
    <legend><Clock3 size={15}/> Local schedules</legend>
    {review?<div className="save-summary" role="group" aria-label="Exact schedule review">
      <Details entry={review.entry}/>
      {review.actions.length>0&&<p>Read only · {review.actions.join(" → ")}</p>}
      <p>Allow unattended runs with a local scheduler until the time above? Runs over five minutes late are skipped. Results stay in the local inbox.</p>
      <div className="skill-actions">
        <button onClick={()=>send({operation:"dismiss"})}>Dismiss</button>
        <button className="primary" onClick={()=>send({operation:"approve",token:review.token})}>Approve this schedule</button>
      </div>
    </div>:edit?<Draft entry={edit==="new"?undefined:edit} fixed={editor.fixed}
      cancel={()=>setEdit(undefined)} save={request=>{setEdit(undefined);send(request);}}/>:<>
      <div className="skill-actions">
        <button onClick={()=>setEdit("new")}>New schedule</button>
        <button disabled={!running&&!entries.some(s=>s.next&&s.authorized_until)} onClick={()=>send({operation:running?"stop":"start"})}>
          {running?"Stop desktop scheduler":"Run approved schedules"}
        </button>
      </div>
      <p>{running?"Running here while idle.":"Desktop scheduler off."} Starting it runs all approved local schedules while the app stays open. Closing the app ends this runner. Pause a schedule to withdraw its approval.</p>
      {!!entries.length&&<label>Approval duration<select value={duration} onChange={e=>setDuration(e.target.value)}>
        {[1,7,14,30].map(n=><option key={n} value={n}>{n} {n===1?"day":"days"}</option>)}
      </select></label>}
      {entries.map(entry=>{
        const enabled=entry.next && entry.authorized_until && entry.authorized_until*1000>Date.now();
        return <div key={entry.id} className="note-row"><div>
          <small>{enabled?"Approved":"Disabled"} · #{entry.id}</small>
          <Details entry={entry}/>
          {entry.last_result&&<small>Last result {entry.last?date(entry.last):""} · {entry.last_result}</small>}
        </div>
        <div className="skill-actions">
          <button onClick={()=>setEdit(entry)}>Edit</button>
          {enabled?<button onClick={()=>send({operation:"pause",key:key(entry)})}>Pause</button>:
            <button onClick={()=>send({operation:"review",key:key(entry),days:Number(duration)})}>Review schedule</button>}
        </div></div>;
      })}
    </>}
  </fieldset>;
}
