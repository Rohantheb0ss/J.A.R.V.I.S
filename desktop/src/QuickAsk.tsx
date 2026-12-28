import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type ReactNode, type SyntheticEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, ChevronDown, Maximize2, Square, X, ShieldCheck, AudioLines, Ellipsis, MessageCircle } from "lucide-react";
import { displayOptions } from "./lib/display";
import { GlassOrb, type OrbGaze } from "./GlassOrb";
import { ResponseMarkdown } from "./Markdown";
import type { Update } from "./App";
import { TaskProgress } from "./Continuity";
import { Dictation, type DictationStage } from "./Dictation";

export function quickControl(action:string, options:Record<string,unknown>={}) {
  return invoke<void>("quick_control",{command:{action,...options}});
}

const shortcuts = {
  register: ["quick-ask.binding", "Ctrl+Alt+Space", "Quick Ask", "Shortcut", "Apply shortcut"],
  ink: ["ink.binding", "Ctrl+Alt+D", "Desktop ink", "Drawing", "Apply drawing shortcut"],
  pilot: ["pilot.binding", "Ctrl+Alt+P", "Pilot", "Pilot", "Apply Pilot shortcut"],
  emergency: ["pilot.stop.binding", "Ctrl+Alt+Shift+P", "Stop Pilot", "Stop Pilot", "Apply stop shortcut"],
} as const;

export function useShortcut(action:keyof typeof shortcuts="register", enabled=true) {
  const [shortcutKey,defaultKey,feature,field,apply]=shortcuts[action];
  const [binding, setBinding] = useState(()=>localStorage.getItem(shortcutKey) ?? defaultKey);
  const [error,setError]=useState("");
  const [pending,setPending]=useState(false);
  async function register(next:string) {
    setPending(true);
    try {
      await quickControl(action,{binding:next});
      setBinding(next);
      setError("");
      localStorage.setItem(shortcutKey,next);
    } catch (reason) {
      setError(typeof reason==="string" ? reason : "Could not save the "+feature+" shortcut.");
    } finally {
      setPending(false);
    }
  }
  useEffect(()=>{
    if(enabled) void register(binding);
    else void quickControl(action,{binding:""}).catch(()=>setError("Could not release the shortcut."));
  },[enabled]);
  return {binding,register,error,pending,defaultKey,feature,field,apply};
}

// Mounted only with the Settings section. Leave native hotkeys and text entry alone.
export function mirrorShortcutKeys(section: HTMLElement | null) {
  if (!section) return;
  const reset = () => section.querySelectorAll("kbd[data-down]").forEach(cap => cap.removeAttribute("data-down"));
  const reflect = (event: KeyboardEvent) => {
    const down = event.type === "keydown";
    if (down && (event.repeat || event.isComposing || document.hidden ||
      (event.target instanceof Element && event.target.closest("input,textarea,select,[contenteditable],dialog")))) return;
    const key = event.key === "Control" ? "Ctrl" : event.key === " " ? "Space"
      : event.code.startsWith("Digit") ? event.code.slice(5)
      : event.key.length === 1 ? event.key.toUpperCase() : event.key;
    for (const cap of section.querySelectorAll("kbd")) {
      if (cap.textContent === key) cap.toggleAttribute("data-down", down);
    }
  };
  window.addEventListener("keydown", reflect);
  window.addEventListener("keyup", reflect);
  window.addEventListener("blur", reset);
  document.addEventListener("visibilitychange", reset);
  return () => {
    window.removeEventListener("keydown", reflect);
    window.removeEventListener("keyup", reflect);
    window.removeEventListener("blur", reset);
    document.removeEventListener("visibilitychange", reset);
  };
}

export function ShortcutSettings({shortcut}:{shortcut:ReturnType<typeof useShortcut>}) {
  const {binding,register,error,pending,defaultKey,feature,field,apply}=shortcut;
  const current=binding || defaultKey;
  const split=current.lastIndexOf("+");
  const [mods,setMods]=useState(current.slice(0,split));
  const [key,setKey]=useState(current.slice(split+1));
  const value=mods+"+"+key;
  const label=binding ? apply : "Enable "+feature;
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
        <select aria-label={field+" modifiers"} value={mods} onChange={e=>setMods(e.target.value)}>
          {["Ctrl+Alt","Ctrl+Shift","Alt+Shift","Ctrl+Alt+Shift"].map(m=><option key={m}>{m}</option>)}
        </select>
        <select aria-label={field+" key"} value={key} onChange={e=>setKey(e.target.value)}>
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

function QuickBar({phase, reduced, submit, children, gaze}: {
  gaze?: OrbGaze;
  phase: string;
  reduced: boolean;
  submit?: () => void;
  children: ReactNode;
}) {
  const Shell = submit ? "form" : "div";
  return <div className="quick-bar">
    <div className="quick-orb"><GlassOrb phase={phase} reduced={reduced} quiet gaze={gaze} /></div>
    <Shell className="command" data-reduced={reduced} onSubmit={(event:SyntheticEvent)=>{event.preventDefault();submit?.();}}>
      <CommandRim/>
      {children}
    </Shell>
  </div>;
}

// Every native visibility change supersedes a pending animated dismissal.
function useQuickExit() {
  const [closing,setClosing]=useState(false);
  const pending=useRef<{timer?:number}>(undefined);
  useLayoutEffect(()=>()=>window.clearTimeout(pending.current?.timer),[]);
  function reset() {
    window.clearTimeout(pending.current?.timer);
    pending.current=undefined;
    setClosing(false);
  }
  function dismiss(hide:()=>void, immediate:boolean) {
    if (pending.current) return;
    pending.current={};
    setClosing(true);
    if (immediate || document.hidden || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
      hide();
      return;
    }
    pending.current.timer=window.setTimeout(hide,165);
  }
  return {closing, reset, dismiss};
}

export function QuickAskPreview({reduced}:{reduced:boolean}) {
  const [open,setOpen]=useState(false);
  const exit=useQuickExit();
  const visible=open && !exit.closing;
  return <div className="quick-ask quick-preview" data-liquid="true" data-reduced={reduced} data-closing={exit.closing}>
    <button type="button" aria-expanded={visible} onClick={()=>{
      if (visible) exit.dismiss(()=>setOpen(false),reduced);
      else {exit.reset();setOpen(true);}
    }}>{visible ? "Hide Quick Ask" : "Open Quick Ask"}</button>
    {open && <QuickBar phase="idle" reduced={reduced}>
      <span className="spacer">Ask J.A.R.V.I.S.</span><ArrowUp aria-hidden="true"/>
    </QuickBar>}
  </div>;
}

type Task = Extract<Update,{kind:"task"}>;
type Position = {above:boolean; reduced:boolean; theme:number};

function Checklist({task}:{task:Task}) {
  return <>
    <TaskProgress task={task}/>
    {task.steps.map((step,i)=><div className="step" key={i}>{step.label} · {step.historical?"historical":step.state}{step.partial && " · partial"}</div>)}
  </>;
}

export function QuickAsk() {
  const [position,setPosition]=useState<Position>();
  const [draft,setDraft]=useState("");
  const [answer,setAnswer]=useState("");
  const [streaming,setStreaming]=useState(false);
  const [task,setTask]=useState<Task>();
  const lastChecklist=useRef<Task | undefined>(undefined);
  const [previous,setPrevious]=useState<Task>();
  const [showPrevious,setShowPrevious]=useState(false);
  const [error,setError]=useState("");
  const [busy,setBusy]=useState(false);
  const pending=useRef(false);
  const [sending,setSending]=useState(false);
  const [stage,setStage]=useState<DictationStage>();
  const dictating=!!stage;
  const exit=useQuickExit();
  const gaze=useRef<OrbGaze["current"]>(null);
  const [voiceScope,setVoiceScope]=useState(0);
  const field=useRef<HTMLInputElement>(null);
  const reply=useRef<HTMLDivElement>(null);
  const pinned=useRef(true);
  const running=!!task && ["queued","running","cancelling","awaiting_approval"].includes(task.state);
  const waiting = task?.state === "awaiting_approval";
  const panel = !!(answer || task || error || busy || sending);
  const state = waiting ? "Waiting for approval" : streaming ? "Replying" :
    running ? "Working" : busy || sending ? "Thinking" : answer ? "Reply" : "";
  const StatusIcon = waiting ? ShieldCheck : streaming ? AudioLines : state === "Reply" ? MessageCircle : Ellipsis;

  function control(action:string) {
    void quickControl(action).catch(()=>{
      exit.reset();
      setError("Window unavailable. Try the main workspace.");
    });
  }
  function dismiss() {
    if (position) exit.dismiss(()=>control("hide"),position.reduced || dictating);
  }
  const nativeClose=useEffectEvent(dismiss);
  useEffect(()=>{
    // Dictation replaces the focused button. Escape must still reach this WebView.
    const escape=(event:KeyboardEvent)=>{
      if (event.key==="Escape" && !event.defaultPrevented && !event.isComposing && !event.repeat) {
        event.preventDefault();
        nativeClose();
      }
    };
    window.addEventListener("keydown",escape);
    const handlers=[
      listen<boolean|null>("quick-visible",({payload})=>{
        exit.reset();
        if(payload===null) {setVoiceScope(n=>n+1);setPosition(undefined); return;}
        setPosition({above:payload,...displayOptions()});
      }),
      listen<[number,number]>("quick-gaze",({payload:[x,y]})=>gaze.current?.(x,y),{target:"quick"}),
      listen<boolean>("quick-side",({payload:above})=>setPosition(p=>p && {...p,above}),{target:"quick"}),
      listen("quick-close",()=>nativeClose()),
      listen<Update>("assistant",({payload:e})=>{
        switch(e.kind){
          case "profile_changed":
            lastChecklist.current=undefined;
            setPrevious(undefined);
            setShowPrevious(false);
            setVoiceScope(n=>n+1);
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
            setPrevious(lastChecklist.current);
            setShowPrevious(false);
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
            if(e.steps.length && ["completed","cancelled","failed","partial"].includes(e.state)) {
              lastChecklist.current={kind:"task",id:e.id,state:e.state,steps:e.steps};
            }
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
      }, { target: "quick" }),
    ];
    void Promise.all(handlers).then(()=>quickControl("ready")).catch(()=>setError("Quick Ask unavailable."));
    return ()=>{
      window.removeEventListener("keydown",escape);
      handlers.forEach(listener=>void listener.then(off=>off()));
    };
  },[]);
  const shown=!!position && !exit.closing;
  const follow=!draft && !dictating && !panel && !running;
  useEffect(()=>{
    if(!shown)return;
    const media=window.matchMedia?.("(prefers-reduced-motion: reduce)");
    const refresh=()=>setPosition(p=>p && {...p,...displayOptions()});
    window.addEventListener("storage",refresh);
    media?.addEventListener?.("change",refresh);
    return ()=>{
      window.removeEventListener("storage",refresh);
      media?.removeEventListener?.("change",refresh);
    };
  },[shown]);
  useEffect(()=>{
    if(!shown || position?.reduced)return;
    let held=false;
    const motion=(mode:"follow"|"eyes"|"off")=>void quickControl("motion",{mode}).catch(()=>{});
    const stop=()=>{held=false;motion("off");};
    const resume=()=>motion(document.hidden?"off":follow&&!held?"follow":"eyes");
    const down=()=>{held=true;resume();};
    const up=()=>{held=false;resume();};
    window.addEventListener("blur",stop);
    window.addEventListener("focus",resume);
    window.addEventListener("pointerdown",down);
    window.addEventListener("pointerup",up);
    window.addEventListener("pointercancel",up);
    document.addEventListener("visibilitychange",resume);
    resume();
    return ()=>{
      window.removeEventListener("blur",stop);
      window.removeEventListener("focus",resume);
      window.removeEventListener("pointerdown",down);
      window.removeEventListener("pointerup",up);
      window.removeEventListener("pointercancel",up);
      document.removeEventListener("visibilitychange",resume);
      stop();
    };
  },[shown,position?.reduced,follow]);
  useLayoutEffect(()=>{
    if(position && !dictating && document.activeElement===document.body) field.current?.focus({preventScroll:true});
  },[position,dictating]);
  useEffect(()=>{
    if(!position || exit.closing) return;
    let active=true;
    void quickControl("panel",{visible:panel}).catch(()=>{if(active) control("open");});
    return ()=>{active=false;};
  },[panel,position,exit.closing]);
  useEffect(()=>{
    const el=reply.current;
    if(el && pinned.current) el.scrollTop=waiting ? 0 : el.scrollHeight;
  },[answer,task,position,waiting]);
  if(!position) return null;
  const {above,theme,reduced}=position;
  const submit=()=>{
    if(exit.closing || pending.current || busy || running || dictating || !draft.trim()) return;
    pending.current=true;
    setSending(true);
    setError("");
    void invoke("dispatch",{input:{kind:"ask",text:draft}}).catch(()=>{
      pending.current=false;
      setSending(false);
      setError("Message could not be submitted. Your draft is still here.");
    });
  };
  const phase=stage==="processing" ? "thinking" : stage ?? (busy||running ? "thinking" : "idle");
  return <main className="quick-ask" data-above={above} data-theme={theme} data-liquid="true"
    data-reduced={reduced} data-closing={exit.closing} inert={exit.closing}>
    <QuickBar phase={phase} reduced={reduced} submit={submit} gaze={gaze}>
        <input ref={field} disabled={dictating} value={draft} onChange={event=>setDraft(event.target.value)}
          aria-label="Quick Ask" placeholder="Ask J.A.R.V.I.S." autoComplete="off" maxLength={16384}/>
        <Dictation target="quick" key={voiceScope} disabled={busy||running||sending} onError={setError} onStage={setStage} onDraft={text=>{
          const next=[draft.trimEnd(),text].filter(Boolean).join(" ");
          if(new TextEncoder().encode(next).length>16384) setError("Dictation would exceed 16 KiB. Shorten your draft first.");
          else setDraft(next);
        }}/>
        {busy||running ? <button key="cancel" type="button" aria-label="Cancel" title="Cancel"
          onClick={()=>void invoke("dispatch",{input:{kind:"cancel"}}).catch(()=>setError("Cancellation unavailable."))}><Square/></button> :
          <button key="send" className="primary" title="Send" aria-label="Send" disabled={dictating||sending||!draft.trim()}><ArrowUp/></button>}
        <button type="button" title="Open in J.A.R.V.I.S." aria-label="Open in J.A.R.V.I.S." onClick={()=>control("open")}><Maximize2/></button>
        <button type="button" title="Hide (Esc)" aria-label="Hide" onClick={dismiss}><X/></button>
    </QuickBar>
    {panel && <div className="quick-response" ref={reply} role="log" tabIndex={0}
      onScroll={e=>{const el=e.currentTarget;pinned.current=el.scrollTop+el.clientHeight>=el.scrollHeight-24;}}>
      {error && <p role="alert">{error}</p>}
      {!error && state && <div className="quick-status" data-state={state} role="status">
        <StatusIcon aria-hidden="true"/>{state}
        {waiting && <button onClick={()=>control("open")}>Review in app</button>}
      </div>}
      {answer && <ResponseMarkdown text={answer} draft={streaming}/>}
      {task && (!waiting || task.objective || task.steps.length > 0 || task.error || task.result) && <section>
        <small>{task.objective || "Task"} · </small><Checklist task={task}/>
        {task.result && task.result!==answer && <ResponseMarkdown text={task.result}/>}
        {task.error && <p role="alert">{task.error}</p>}
      </section>}
      {previous && <section>
        <button aria-expanded={showPrevious} onClick={()=>setShowPrevious(value=>!value)}>Previous checklist</button>
        {showPrevious && <Checklist task={previous}/>}
      </section>}
    </div>}
  </main>;
}
