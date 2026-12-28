import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, Camera, Check, ChevronDown, Eye, GripHorizontal, Monitor, MousePointer2, Play, SkipForward, Square, X } from "lucide-react";
import { Dictation, type DictationHandle, type DictationStage } from "./Dictation";
import { GlassOrb } from "./GlassOrb";
import { OrbControl } from "./OrbControl";
import { ReleaseApproval } from "./ReleaseApproval";
import { useOverlayDisplay } from "./lib/display";
import "./Pilot.css";

type History = {
  revision: number;
  handoff?:boolean;
  stale_tail?:boolean;
  act: boolean;
  objective: string;
  latest: string;
  verified: string[];
  pending: string[];
  uncertain: boolean;
  incomplete: number;
  observed: number;
  finished: boolean;
  budget: number;
};
type Info = {
  epoch: number;
  target: string | null;
  shortcut: string;
  emergency: string;
  control: boolean;
  inspection: boolean;
  vision:boolean;
  history: History | null;
};
type Reply = { preview?:string; page?:[number,number]; equation?:string; message:string; step?:string; watching:boolean; finished:boolean; pilot?:History };
type Review = { kind:"guide_approval"; id:string; action:boolean; preview:string };
type Candidate={kind:"pilot_candidate";id:number;label:string|null};
type Notice = Review | Candidate | { kind:"guide_ended" | "dismiss" | "pilot_paused" }
  | { kind:"pilot_direction"; degrees:number }
  | { kind:"desktop_status"; state:string; message:string };
type Command = {action:"ask"; act:boolean; text:string} | {action:"tick" | "skip" | "capture"} |
  {action:"explain";text:string} | {action:"slide";index:number};

function Details({history, emergency}: {history:History|null; emergency?:string}) {
  return <section className="pilot-details" aria-label="Session details">
    {history?.objective && <>
      <b>Original request</b><p>{history.objective}</p>
      {history.latest !== history.objective && <><b>Latest request</b><p>{history.latest}</p></>}
      {history.observed>0&&<p>Changes observed in Guide · {history.observed}</p>}
      <b>Verified operations</b>
      {history.verified.length ? <ol>{history.verified.map((step,i)=><li key={i}>{step}</li>)}</ol> : <p>None recorded</p>}
      {history.uncertain && <p className="pilot-warning">An action may have happened. Check the app before starting a fresh session.</p>}
      {!!history.pending.length && <><b>Remaining · not executed</b><p>{history.pending.join(" · ")}</p></>}
      <p>{history.budget} requests left in this session</p>
    </>}
    <b>Permissions</b>
    <p>Read controls only after approval. Each action needs a separate confirmation. Visual guide needs a separate local capture and a separate decision to send the preview.</p>
    <p>{emergency ? "Stop with "+emergency : "Stop shortcut unavailable. Use Stop or check Settings."}</p>
  </section>;
}

export function Pilot() {
  const {theme,reduced}=useOverlayDisplay();
  const [info,setInfo]=useState<Info>();
  const [act,setAct]=useState(false);
  const [choosing,choose]=useState(false);
  const [candidate,offer]=useState<Candidate>();
  const [partial,setPartial]=useState("");
  const [visual,setVisual]=useState(false);
  const [zoom,setZoom]=useState(false);
  const [stepKind,setStepKind]=useState<Command["action"]>();
  const [details,expand]=useState(false);
  const [draft,renderDraft]=useState("");
  const draftText=useRef("");
  function setDraft(text:string){ draftText.current=text; renderDraft(text); }
  const [review,setReview]=useState<Review>();
  const [reply,setReply]=useState<Reply>();
  const [message,status]=useState("");
  const [error,fail]=useState("");
  const [busy,setBusy]=useState(false);
  const [acting,setActing]=useState(false);
  const [direction,point]=useState<number>();
  const [paused,setPaused]=useState(false);
  const [stopping,setStopping]=useState(false);
  const [pressed,setPressed]=useState(false);
  const [stage,setStage]=useState<DictationStage>();
  const mic=useRef<DictationHandle>(null), level=useRef(0);
  const input=useRef<HTMLInputElement>(null), body=useRef<HTMLDivElement>(null);
  const composing=useRef(false), mounted=useRef(false);
  const generation=useRef(0), active=useRef<Command | null>(null);
  const deciding=useRef(""), stoppingNow=useRef(false);
  const intent=useRef(0), admitted=useRef(false);
  const retiring=useRef<Promise<Info|undefined> | null>(null);
  const history=info?.history??null;
  const preview=reply?.preview;
  const page=reply?.page;
  const watching=!!reply?.watching && !paused;
  const available=!!info?.target && info.inspection && (!act || (info.control && !history?.uncertain));
  const resume=available && !visual && !choosing && !history?.handoff && !history?.stale_tail && history?.act===act && history.latest && !history.finished && history.budget>0 &&
    !history.uncertain && !(act && history.incomplete>0) && !busy && !stopping && !watching && (paused || !!history.pending.length);
  const verified=act && reply?.finished && history?.finished && !!history.verified.length && !history.uncertain && !history.pending.length;
  const blocked=!!review || stopping || busy || watching || choosing;
  const steering=!!review || busy || watching;
  const focus=()=>input.current?.focus({preventScroll:true});

  async function refresh(version:number) {
    try {
      const update=await invoke<Info>("pilot_info");
      if (mounted.current && version===generation.current) {
        setInfo(update);
        return update;
      }
    } catch {
      if (mounted.current && version===generation.current) {
        setInfo(undefined);
        fail("Could not check the selected window. Close and reopen Pilot.");
      }
    }
  }

  // Invalidate the renderer synchronously. Only Rust can retire the operation
  // and issue a fresh epoch for a new request.
  function invalidate(voice=false) {
    generation.current++;
    active.current=null;
    if(!voice)mic.current?.cancel();
    choose(false);
    offer(undefined);
    setVisual(false);
    setZoom(false);
    setStepKind(undefined);
    setReview(undefined);
    setReply(undefined);
    setBusy(false);
    setActing(false);
    point(undefined);
    setPaused(true);
  }
  function stop(nextMode?:boolean, reason="Paused. Review the app before continuing.", voice=false) {
    intent.current++;
    if(!voice)mic.current?.cancel();
    if(retiring.current)return retiring.current;
    const waiting=retire(nextMode,reason,voice);
    retiring.current=waiting;
    void waiting.then(()=>{if(retiring.current===waiting)retiring.current=null;});
    return waiting;
  }

  async function retire(nextMode:boolean|undefined,reason:string,voice:boolean) {
    stoppingNow.current=true;
    const pending=admitted.current?null:active.current;
    const priorIntent=intent.current;
    invalidate(voice);
    const version=generation.current;
    setStopping(true);
    fail("");
    status("Stopping… An action in progress may finish.");
    try {
      await invoke("pilot_stop");
      if (!mounted.current || generation.current!==version) return;
      if (nextMode!==undefined) setAct(nextMode);
      const fresh=await refresh(version);
      if(fresh){
        status(reason);
        // Until the inspection is granted Rust keeps this request out of context.
        if(pending?.action==="ask" && pending.text && !draftText.current &&
            (pending.text!==fresh.history?.latest || fresh.history.handoff) && intent.current===priorIntent){
          setDraft(pending.text);
        }
      }
      return fresh;
    } catch {
      setInfo(undefined);
      fail("Could not confirm Stop. Use the emergency shortcut or close Pilot and check the app.");
    } finally {
      stoppingNow.current=false;
      if (mounted.current) setStopping(false);
    }
  }
  async function beforeVoice(){
    intent.current++;
    if(choosing)return false;
    if(steering || active.current || visual || retiring.current){
      return !!(await stop(undefined,"Paused for your correction. Review the draft before sending.",true));
    }
    return true;
  }

  async function pick(id?:number){
    if(!info || stoppingNow.current)return;
    mic.current?.cancel();
    const pause=id===undefined?stop(undefined,""):info;
    const original=intent.current;
    const fresh=await pause;
    if(!fresh || !mounted.current || original!==intent.current)return;
    const version=generation.current;
    try{
      await invoke("pilot_pick",{epoch:fresh.epoch,id:id??null});
      if(!mounted.current || generation.current!==version)return;
      fail("");
      choose(id===undefined);
      offer(undefined);
      if(id!==undefined){
        setInfo(undefined);
        await refresh(version);
        if(version===generation.current)status("Window selected. Ask for the next step to request inspection.");
      }
    }catch(e){
      if(mounted.current && generation.current===version)fail(typeof e==="string"?e:"Could not change windows. Press Stop and try again.");
    }
  }

  function close() {
    invalidate();
    setInfo(undefined);
    void invoke("pilot_close").catch(()=>fail("Could not close Pilot. Try the shortcut again."));
  }

  const notice=useEffectEvent((event:(Notice | {kind:"pilot_shortcut";binding:string}) & {epoch?:number})=>{
    if (!mounted.current || (event.epoch!==undefined && info?.epoch!==event.epoch)) return;
    switch(event.kind) {
      case "pilot_candidate":
        if(choosing){offer(event);fail("");}
        break;
      case "pilot_shortcut":
        setInfo(current=>current && {...current,emergency:event.binding});
        break;
      case "pilot_paused":
        void stop();
        break;
      case "guide_ended":
        if (stoppingNow.current) return;
        invalidate();
        setInfo(undefined);
        status("Paused. Check the window before continuing.");
        void refresh(generation.current);
        break;
      case "dismiss":
        setReview(undefined);
        break;
      case "guide_approval":
        if (!active.current || event.id===deciding.current || (event.action && !act)) return;
        mic.current?.cancel();
        if(event.action)admitted.current=true;
        setReview(event);
        break;
      case "pilot_direction":
        if (active.current && act && Number.isFinite(event.degrees)) point(event.degrees);
        break;
      case "desktop_status":
        if (!active.current || !act) return;
        admitted.current=true;
        setActing(event.state==="executing");
        status(event.message);
        if (event.state==="paused") void stop(undefined,"Paused — you took control. "+event.message);
        break;
    }
  });
  const escape=useEffectEvent(close);
  useEffect(()=>{
    mounted.current=true;
    const version=generation.current;
    const off=listen<Notice>("guide-status",({payload})=>notice(payload),{target:"ink"});
    void off.then(()=>{ if (mounted.current) void refresh(version); })
      .catch(()=>fail("Could not connect to Pilot. Close and try again."));
    const blur=()=>mic.current?.cancel();
    const key=(e:KeyboardEvent)=>{
      if(e.key==="Escape"&&!e.isComposing&&!e.repeat){e.preventDefault();escape();}
    };
    window.addEventListener("keydown",key);
    window.addEventListener("blur",blur);
    return ()=>{
      mounted.current=false;
      generation.current++;
      window.removeEventListener("keydown",key);
      window.removeEventListener("blur",blur);
      void off.then(unlisten=>unlisten()).catch(()=>{});
    };
  },[]);
  useLayoutEffect(()=>{
    if (!stage && !review && document.activeElement===document.body) focus();
  },[stage,review]);
  useLayoutEffect(()=>{
    if(body.current)body.current.scrollTop=0;
  },[review?.id,message,reply?.step]);

  async function request(command:Command) {
    if (!available || !info || active.current || stoppingNow.current || review || stage || choosing || document.hidden) return;
    let current=info;
    if(command.action==="capture" || (visual && command.action==="ask")){
      const waiting=stop(undefined,"");
      const original=intent.current;
      const fresh=await waiting;
      if(!fresh || original!==intent.current || !mounted.current || document.hidden)return;
      current=fresh;
    }
    const version=++generation.current;
    active.current=command;
    admitted.current=false;
    if(command.action!=="tick") {
      setStepKind(command.action);
      if(command.action==="capture")setVisual(true);
      setBusy(true);
      setPaused(false);
      fail("");
      status(command.action==="skip" ? "Checking the next control…" : "Requesting "+(act?"action review":"guidance")+"…");
      if(command.action==="capture") status("Checking the selected window for a local preview…");
      if(command.action==="explain") status("Checking the preview before requesting transmission…");
      if(command.action==="ask" || command.action==="explain") {
        setReply(undefined);
        setDraft("");
      }
    }
    try {
      const next=await invoke<Reply>("pilot_request",{command,epoch:current.epoch});
      if(!mounted.current || generation.current!==version) return;
      if(next.pilot) setInfo(current=>current && {...current,history:next.pilot!});
      setReply(next);
      status(next.message);
    } catch(reason) {
      if(!mounted.current || generation.current!==version) return;
      setReply(undefined);
      if(command.action==="ask" || command.action==="explain") setDraft(command.text);
      if(command.action==="capture"||visual){
        await stop(undefined,"");
        if(mounted.current)fail(typeof reason==="string"?reason:"Visual guide stopped. The image was discarded.");
        return;
      }
      status("");
      fail(typeof reason==="string"?reason:"Request interrupted. Check the window before trying again.");
      await refresh(version);
    } finally {
      if(mounted.current && generation.current===version) {
        active.current=null;
        setBusy(false);
        setActing(false);
        point(undefined);
        setReview(undefined);
      }
    }
  }
  useEffect(()=>{
    if(!preview)return;
    const expire=window.setTimeout(()=>void stop(undefined,"Preview expired. Request a new one to continue."),90_000);
    return ()=>window.clearTimeout(expire);
  },[preview]);

  const tick=useEffectEvent(()=>{ if (!document.hidden) void request({action:"tick"}); });
  const hide=useEffectEvent(()=>{ if (document.hidden) void stop(); });
  useEffect(()=>{
    if(!watching && !visual && !choosing) return;
    const timer=watching && !act && !busy ? window.setInterval(tick,650) : undefined;
    document.addEventListener("visibilitychange",hide);
    return ()=>{
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange",hide);
    };
  },[watching,act,busy,visual,choosing]);

  function decide(allow:boolean) {
    if(!review || !active.current || deciding.current===review.id || stoppingNow.current) return;
    const version=generation.current;
    deciding.current=review.id;
    setReview(undefined);
    status(allow?"Checking your decision…":"Declining request…");
    void invoke("guide_decide",{id:review.id,allow}).catch(()=>{
      if (version===generation.current) void stop();
    });
  }
  function changeMode(value:boolean) {
    if(value===act || stoppingNow.current) return;
    if(active.current || history || watching || paused || visual || choosing) void stop(value);
    else {setAct(value);setReply(undefined);status("");fail("");}
  }
  function panel(mode:string) {
    void invoke("ink_board",{mode}).catch(()=>fail("Could not move the panel. Try dragging the header."));
  }
  const phase=review?"approval":error?"error":stage==="processing"?"thinking":stage ??
    (acting?"executing":busy?"thinking":paused?"cancelled":"idle");
  const label=review?"Waiting for approval":stage==="listening"?"Listening":stage==="processing"?"Transcribing":
    stopping?"Pausing":stage==="connecting"?"Connecting":error?"Blocked":choosing?"Choosing":preview?"Review image":acting?"Acting":busy?"Thinking":
    history?.uncertain?"Check outcome":paused?"Paused":watching?"Guiding":verified?"Verified":act?"Review required":"Read only";
  const help=!info?"Checking availability…":!info.inspection?"Enable system details and UI inspection at launch.":
    !info.target?info.shortcut?"Choose a window, then use "+info.shortcut+" over the app you want.":"Set a Pilot shortcut in Settings.":
    act?"Describe the action. Review the exact control and effect before approving.":
    info.vision?"Ask about a control, or use the camera for a chart or a missing control. I’ll ask before capturing or sending an image.":"Ask about this window. I’ll point out the controls and let you take each step.";
  return <main className="pilot" data-theme={theme} data-liquid="true" data-reduced={reduced}
    data-phase={phase} data-review={!!review} aria-label="Pilot">
    <header onMouseDown={e=>{
      if(e.button || (e.target as Element).closest("button,.orb-anchor"))return;
      e.preventDefault();
      panel("drag");
    }}>
      <div className="orb-anchor">
        <GlassOrb cinematic quiet phase={phase} reduced={reduced} pressed={pressed} level={level}/>
        <OrbControl canHold={!choosing&&!stage} disabled={choosing||!info} problem={error}
          focus={focus} press={setPressed} dispatch={(action,id)=>{
            if(action==="hold_start")mic.current?.hold(id);
            else mic.current?.release(id,action==="hold_finish");
          }}/>
        {acting&&direction!==undefined&&<span className="pilot-glint" aria-hidden="true" style={{transform:"rotate("+direction+"deg)"}}/>}
        {verified&&<span className="pilot-verified"><Check/></span>}
      </div>
      <div className="pilot-title">
        <b>Pilot</b><GripHorizontal/>
        <button type="button" className="pilot-target" aria-label={info?.target?"Change window":"Choose window"}
          title={info?.target?"Change window · "+info.target:"Choose window"} disabled={!info?.inspection||!info.shortcut||stopping||choosing}
          onClick={()=>void pick()}><Monitor/><span>{info?.target || "Choose window"}</span><ChevronDown/></button>
      </div>
      <button className="pilot-stop" type="button" aria-label="Stop" title={info?.emergency?"Stop · "+info.emergency:"Stop"}
        disabled={stopping} onClick={()=>void stop()}><Square/>Stop</button>
      <button type="button" aria-label="Close Pilot" title="Close Pilot (Esc)" onClick={close}><X/></button>
    </header>
    <div className="pilot-tools">
      <div role="group" aria-label="Pilot mode">
        <button aria-pressed={!act} disabled={!!stage||stopping} onClick={()=>changeMode(false)}><Eye/>Guide</button>
        <button aria-pressed={act} disabled={!info?.control||!!stage||stopping} onClick={()=>changeMode(true)}
          title={info?.control?"Review supported actions":"Act needs --allow-ui-control at launch"}><MousePointer2/>Act</button>
      </div>
      {!act && info?.vision && <button className="pilot-camera" aria-label="Visual guide"
        title="Visual guide · Review a local image of this window before sharing it with ChatGPT"
        disabled={!available || steering || choosing || stopping || !!stage || !!preview}
        onClick={()=>void request({action:"capture"})}><Camera/></button>}
      <span role="status">{label}</span>
      <button aria-label={details?"Hide details":"Show details"} title="Session details" aria-expanded={details}
        onClick={()=>{expand(!details);panel(details?"compact":"expand");}}><ChevronDown/></button>
    </div>
    <div className="pilot-content" ref={body} tabIndex={0}>
      {choosing?<div aria-live="polite">
        <strong>{candidate?.label || "Choose a window"}</strong>
        <p>{candidate?.label?"Use this window for the next request? Inspection still requires permission.":
          (candidate?"Unavailable. ":"")+"Focus the exact window, then press "+info?.shortcut+". No inspection yet."}</p>
        {error&&<p role="alert">{error}</p>}
      </div>:review?<div role="alertdialog" aria-labelledby="pilot-review" aria-describedby="pilot-preview">
        <strong id="pilot-review">{review.action?"Confirm exact action":stepKind==="explain"?"Review image transmission":stepKind==="capture"?"Review local access":"Allow read-only inspection?"}</strong>
        <p id="pilot-preview">{review.preview}</p>
      </div>:<>
        {preview&&<button type="button" className="pilot-preview" aria-label="Enlarge local preview" aria-pressed={zoom} onClick={()=>setZoom(!zoom)}><img alt="Local window preview" src={preview}/></button>}
        {partial&&<p className="pilot-partial"><b>Draft · </b>{partial}</p>}
        {!!reply?.step&&<strong>{reply.step}</strong>}
        {!!reply?.equation&&<p>{reply.equation}</p>}
        {error&&<p role="alert">{error}</p>}
        {!error&&!partial&&<p aria-live="polite">{message||help}</p>}
        {paused && !!history?.verified.length && !details && <p className="pilot-recent">{history.verified.at(-1)}</p>}
        {!details && !!history?.pending.length && <p>{history.stale_tail?"Earlier plan":"Remaining"} · {history.pending.join(" · ")}</p>}
        {act&&history&&history.incomplete>0&&!history.uncertain&&<p className="pilot-warning">Only part of the sequence was verified. Check the app and enter a revised request.</p>}
        {history?.uncertain&&<p className="pilot-warning">Check the outcome in Guide. Reopen Pilot before acting.</p>}
        {info&&!info.emergency&&!details&&<p className="pilot-warning">Stop shortcut unavailable. Use Stop or check Settings.</p>}
        {details&&<Details history={history} emergency={info?.emergency}/>}
      </>}
    </div>
    {choosing?<div className="pilot-decide">
      <button onClick={()=>void stop()}>Cancel</button>
      {candidate?.label && <button className="primary" onClick={()=>void pick(candidate.id)}>Use window</button>}
    </div>:review?<div className="pilot-decide">
      <button autoFocus onClick={()=>decide(false)}>Deny</button>
      <ReleaseApproval key={review.id} label="Approve once" approve={()=>decide(true)}/>
    </div>:<>
      <div className="pilot-actions">
        {preview?<><small>Local · approve before sending</small><button onClick={()=>void stop(undefined,"Preview discarded.")}>Discard</button></>:
          page?<><button disabled={page[0]===0||busy} onClick={()=>void request({action:"slide",index:page[0]-1})}>Previous</button>
          <small>Estimate · {page[0]+1} / {page[1]}</small>
          <button disabled={page[0]+1===page[1]||busy} onClick={()=>void request({action:"slide",index:page[0]+1})}>Next</button></>:
          <small>{stage?"Gemini Live · review before sending":busy||watching?"Hold the orb to interrupt":"Hold the orb to dictate"}</small>}
        {watching&&!page&&<button disabled={busy} onClick={()=>void request({action:"skip"})}><SkipForward/>Skip</button>}
        {!!resume&&!draft.trim()&&!stage&&<button onClick={()=>void request({action:"ask",act,text:""})}><Play/>Resume</button>}
      </div>
    </>}
      <form hidden={choosing} onSubmit={e=>{
        e.preventDefault();
        if(!blocked && !composing.current && draft.trim()) void request(preview?{action:"explain",text:draft.trim()}:{action:"ask",act,text:draft.trim()});
      }}>
        <input aria-label="Pilot prompt" placeholder={preview?"Ask about this image…":paused?"Revise your request…":act?"What should I do?":"What do you need?"}
          ref={input} autoFocus autoComplete="off" maxLength={1600} value={draft}
          onCompositionStart={()=>{composing.current=true;}} onCompositionEnd={()=>{composing.current=false;}}
          onChange={e=>{
            intent.current++;
            mic.current?.cancel();
            if((busy||watching)&&!stoppingNow.current)void stop();
            setDraft(e.target.value);
          }}/>
        <Dictation ref={mic} level={level} disabled={!info || choosing} onStage={setStage}
          startLabel={steering?"Pause and dictate correction":undefined}
          beforeStart={beforeVoice} onPartial={setPartial} onError={fail} onDraft={text=>{
          const next=[draftText.current.trimEnd(),text].filter(Boolean).join(" ");
          if(new TextEncoder().encode(next).length>1600)fail("Draft too long. Try a shorter instruction.");
          else setDraft(next);
        }}/>
        <button type="submit" className="primary" aria-label="Send to Pilot"
          title={preview?"Review sending the image to ChatGPT":act?"Request action review":"Ask for guidance"}
          disabled={!available||blocked||!!stage||!draft.trim()}><ArrowUp/></button>
      </form>
  </main>;
}
