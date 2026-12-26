import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, ChevronDown, Maximize2, Square, X } from "lucide-react";
import { displayOptions } from "./lib/display";
import { GlassOrb } from "./GlassOrb";
import { ResponseMarkdown } from "./Markdown";
import type { Update } from "./App";

export function quickControl(action:string, options:Record<string,unknown>={}) {
  return invoke<void>("quick_control",{command:{action,...options}});
}

export function useShortcut(ink=false) {
  const shortcutKey=ink?"ink.binding":"quick-ask.binding";
  const defaultKey=ink?"Ctrl+Alt+D":"Ctrl+Alt+Space";
  const [binding, setBinding] = useState(()=>localStorage.getItem(shortcutKey) ?? defaultKey);
  const [error,setError]=useState("");
  const [pending,setPending]=useState(false);
  async function register(next:string) {
    setPending(true);
    try {
      await quickControl(ink?"ink":"register",{binding:next});
      setBinding(next);
      setError("");
      localStorage.setItem(shortcutKey,next);
    } catch (reason) {
      setError(typeof reason==="string" ? reason : "Could not save Quick Ask settings.");
    } finally {
      setPending(false);
    }
  }
  useEffect(()=>{void register(binding);},[]);
  return {binding,register,error,pending,defaultKey,ink};
}

export function ShortcutSettings({shortcut}:{shortcut:ReturnType<typeof useShortcut>}) {
  const {binding,register,error,pending,defaultKey,ink}=shortcut;
  const feature=ink?"Desktop ink":"Quick Ask";
  const current=binding || defaultKey;
  const split=current.lastIndexOf("+");
  const [mods,setMods]=useState(current.slice(0,split));
  const [key,setKey]=useState(current.slice(split+1));
  const value=mods+"+"+key;
  const label=binding ? (ink?"Apply drawing shortcut":"Apply shortcut") : "Enable "+feature;
  return <section aria-label={feature} className="quick-settings">
    <details>
      <summary title={"Change "+feature+" shortcut"}>
        <strong>{feature}</strong>
        <span className="key-group">
          {error?"Check shortcut":binding?binding.split("+").map(k=><kbd key={k}>{k}</kbd>):"Off"}
        </span>
        <ChevronDown/>
      </summary>
      <div className="line">
        <select aria-label={ink?"Drawing modifiers":"Shortcut modifiers"} value={mods} onChange={e=>setMods(e.target.value)}>
          {["Ctrl+Alt","Ctrl+Shift","Alt+Shift","Ctrl+Alt+Shift"].map(m=><option key={m}>{m}</option>)}
        </select>
        <select aria-label={ink?"Drawing key":"Shortcut key"} value={key} onChange={e=>setKey(e.target.value)}>
          {["Space",..."ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"].map(k=><option key={k}>{k}</option>)}
        </select>
        {(value!==binding || error)&&<button className="primary" disabled={pending} onClick={()=>void register(value)}>{label}</button>}
        {binding&&<button disabled={pending} onClick={()=>void register("")}>Disable {feature}</button>}
      </div>
    </details>
    {error && <p role="alert">{error}</p>}
  </section>;
}

export function CommandRim() {
  return <span className="command-rim" aria-hidden="true" onAnimationIteration={event=>{
    if (event.animationName !== "command-tint" || !(event.target instanceof HTMLElement)) return;
    const degrees = Math.round(Math.random() * 300 - 150);
    event.target.style.setProperty("--rim-hue", degrees+"deg");
  }}>
    <span/><span/><span/><span className="tinted"/><span/><span className="tinted"/>
  </span>;
}

type Task = Extract<Update,{kind:"task"}>;
type Position = {above:boolean; reduced:boolean; theme:number};

export function QuickAsk() {
  const [position,setPosition]=useState<Position>();
  const [draft,setDraft]=useState("");
  const [answer,setAnswer]=useState("");
  const [streaming,setStreaming]=useState(false);
  const [task,setTask]=useState<Task>();
  const [error,setError]=useState("");
  const [busy,setBusy]=useState(false);
  const pending=useRef(false);
  const [sending,setSending]=useState(false);
  const field=useRef<HTMLInputElement>(null);
  const reply=useRef<HTMLDivElement>(null);
  const pinned=useRef(true);
  const running=!!task && ["queued","running","cancelling","awaiting_approval"].includes(task.state);
  const panel=!!(answer || task || error || busy || sending);

  function control(action:string) {
    void quickControl(action).catch(()=>setError("Window unavailable. Try the main workspace."));
  }
  useEffect(()=>{
    const handlers=[
      listen<boolean|null>("quick-visible",({payload})=>{
        if(payload===null) {setPosition(undefined); return;}
        setPosition({above:payload,...displayOptions()});
      }),
      listen("quick-close",()=>control("hide")),
      listen<Update>("assistant",({payload:e})=>{
        switch(e.kind){
          case "profile_changed":
            pending.current=false;
            setSending(false);
            setDraft("");
            setTask(undefined);
            setError("");
            setAnswer("");
            setStreaming(false);
            break;
          case "quick_rejected":
            pending.current=false;
            setSending(false);
            setError("Finish the current task and use a message up to 16 KiB. Your draft is still here.");
            break;
          case "quick_sent":
            pending.current=false;
            setSending(false);
            setDraft(previous=>previous===e.text?"":previous);
            setTask(undefined);
            setError("");
            setAnswer("");
            setStreaming(false);
            pinned.current=true;
            break;
          case "busy":
            setBusy(e.active);
            break;
          case "delta":
            setStreaming(true);
            setAnswer(text=>(text+e.text).slice(-65536));
            break;
          case "answer":
            setAnswer(e.text);
            setStreaming(false);
            break;
          case "task":
            setTask(e);
            break;
          case "error":
            setAnswer("");
            pending.current=false;
            setSending(false);
            setError(e.message);
            setStreaming(false);
            break;
        }
      }),
    ];
    void Promise.all(handlers).then(()=>quickControl("ready")).catch(()=>setError("Quick Ask unavailable."));
    return ()=>handlers.forEach(listener=>void listener.then(off=>off()));
  },[]);
  useLayoutEffect(()=>{
    if(position) field.current?.focus();
  },[position]);
  useEffect(()=>{
    if(position) void quickControl("panel",{visible:panel}).catch(()=>control("open"));
  },[panel,position]);
  useEffect(()=>{
    const el=reply.current;
    if(el && pinned.current) el.scrollTop=el.scrollHeight;
  },[answer,task,position]);
  if(!position) return null;
  const {above,theme,reduced}=position;
  const submit=()=>{
    if(pending.current || busy || running || !draft.trim()) return;
    pending.current=true;
    setSending(true);
    setError("");
    void invoke("dispatch",{input:{kind:"ask",text:draft}}).catch(()=>{
      pending.current=false;
      setSending(false);
      setError("Message could not be submitted. Your draft is still here.");
    });
  };
  return <main className="quick-ask" data-above={above} data-theme={theme} data-liquid="true" data-reduced={reduced}
    onKeyDown={event=>{
      if(event.key==="Escape" && !event.nativeEvent.isComposing) {event.preventDefault();control("hide");}
    }}>
    <div className="quick-bar">
      <div className="quick-orb"><GlassOrb phase={busy||running?"thinking":"idle"} reduced={reduced} quiet /></div>
      <form className="command" data-reduced={reduced} onSubmit={event=>{event.preventDefault();submit();}}>
        <CommandRim/>
        <input ref={field} value={draft} onChange={event=>setDraft(event.target.value)}
          aria-label="Quick Ask" placeholder="Ask J.A.R.V.I.S." autoComplete="off" maxLength={16384}/>
        {busy||running ? <button key="cancel" type="button" aria-label="Cancel" title="Cancel"
          onClick={()=>void invoke("dispatch",{input:{kind:"cancel"}}).catch(()=>setError("Cancellation unavailable."))}><Square/></button> :
          <button key="send" className="primary" aria-label="Send" disabled={sending||!draft.trim()}><ArrowUp/></button>}
        <button type="button" title="Open in J.A.R.V.I.S." aria-label="Open in J.A.R.V.I.S." onClick={()=>control("open")}><Maximize2/></button>
        <button type="button" title="Hide (Esc)" aria-label="Hide" onClick={()=>control("hide")}><X/></button>
      </form>
    </div>
    {panel && <div className="quick-response" ref={reply} role="log" tabIndex={0}
      onScroll={e=>{const el=e.currentTarget;pinned.current=el.scrollTop+el.clientHeight>=el.scrollHeight-24;}}>
      {error && <p role="alert">{error}</p>}
      {(busy || sending) && !streaming && <small>Working…</small>}
      {answer && <ResponseMarkdown text={answer} draft={streaming}/>}
      {task && <section>
        <small>{task.objective || "Task"} · {task.state}</small>
        {task.steps.map((step,i)=><div className="step" key={i}>{step.label} · {step.state}</div>)}
        {task.result && task.result!==answer && <ResponseMarkdown text={task.result}/>}
        {task.error && <p role="alert">{task.error}</p>}
      </section>}
    </div>}
  </main>;
}
