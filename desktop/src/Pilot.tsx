import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, Check, ChevronDown, GripHorizontal, Monitor, Play, SkipForward, Square, X } from "lucide-react";
import { Dictation, type DictationHandle, type DictationStage } from "./Dictation";
import { GlassOrb } from "./GlassOrb";
import { OrbControl } from "./OrbControl";
import { ReleaseApproval } from "./ReleaseApproval";
import { useOverlayDisplay } from "./lib/display";
import "./Pilot.css";
import { PilotReply } from "./Markdown";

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
  chrome?: boolean;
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
type Command = {action:"ask"; text:string} | {action:"tick" | "skip"} | {action:"slide";index:number};
type Route = "guide" | "act" | "mouse" | "locate" | "explain";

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
    <p>Read controls only after approval. Each action needs a separate confirmation. A visual request needs separate approvals to capture and share the image.</p>
    <p>{emergency ? "Stop with "+emergency : "Stop shortcut unavailable. Use Stop or check Settings."}</p>
  </section>;
}

export function Pilot() {
  const {theme,reduced}=useOverlayDisplay();
  const [info,setInfo]=useState<Info>();
  const [act,setAct]=useState(false);
  const [mouse,setMouse]=useState(false);
  const [choosing,choose]=useState(false);
  const [candidate,offer]=useState<Candidate>();
  const [partial,setPartial]=useState("");
  const [visual,setVisual]=useState(false);
  const [zoom,setZoom]=useState(false);
  const [stepKind,setStepKind]=useState<"capture"|"explain">();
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
  const selecting=useRef(false), hasRun=useRef(false);
  const retiring=useRef<Promise<Info|undefined> | null>(null);
  const history=info?.history??null;
  const preview=reply?.preview;
  const page=reply?.page;
  const watching=!!reply?.watching && !paused;
  const available=!!info?.target && info.inspection;
  const resume=available && !(act && info?.chrome) && !visual && !choosing && !history?.handoff && !history?.stale_tail && history?.act===act && history.latest && !history.finished && history.budget>0 &&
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
    selecting.current=false;
    hasRun.current=false;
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
  function stop(reason="Paused. Review the app before continuing.", voice=false) {
    intent.current++;
    if(!voice)mic.current?.cancel();
    if(retiring.current)return retiring.current;
    const waiting=retire(reason,voice);
    retiring.current=waiting;
    void waiting.then(()=>{if(retiring.current===waiting)retiring.current=null;});
    return waiting;
  }

  async function retire(reason:string,voice:boolean) {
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
      const fresh=await refresh(version);
      if(fresh){
        status(reason);
        // Keep the draft editable until admitted to the actual workflow.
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
      return !!(await stop("Paused for your correction. Review the draft before sending.",true));
    }
    return true;
  }

  async function pick(id?:number){
    if(!info || stoppingNow.current)return;
    mic.current?.cancel();
    const pause=id===undefined?stop(""):info;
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
        setMouse(false);
        setAct(false);
        setInfo(undefined);
        await refresh(version);
        if(version===generation.current)status("Window selected. What would you like me to do?");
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
        if (!active.current || selecting.current || event.id===deciding.current || (event.action && !act)) return;
        mic.current?.cancel();
        if(event.action)admitted.current=true;
        setReview(event);
        break;
      case "pilot_direction":
        if (active.current && !selecting.current && act && Number.isFinite(event.degrees)) point(event.degrees);
        break;
      case "desktop_status":
        if (!active.current || selecting.current || !act) return;
        admitted.current=true;
        setActing(event.state==="executing");
        status(event.message);
        if (event.state==="paused") void stop("Paused — you took control. "+event.message);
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
    // Release the old inspection, image and decisions before changing methods.
    if(command.action==="ask" && command.text && hasRun.current){
      const waiting=stop("");
      const original=intent.current;
      const fresh=await waiting;
      if(!fresh || original!==intent.current || !mounted.current || document.hidden)return;
      current=fresh;
    }
    const version=++generation.current;
    const live=()=>mounted.current && generation.current===version;
    const send=(payload:Command | {action:"ask";act:boolean;text:string} | {action:"capture"} | {action:Route;text:string})=>invoke<Reply>("pilot_request",{command:payload,epoch:current.epoch});
    active.current=command;
    admitted.current=false;
    let image=visual;
    if(command.action!=="tick") {
      setStepKind(undefined);
      setBusy(true);
      setPaused(false);
      fail("");
      status(command.action==="ask"?"Understanding your request…":"Checking the next step…");
    }
    try {
      let next:Reply;
      if(command.action==="ask"){
        const text=command.text;
        setReply(undefined);
        setDraft("");
        let route:Route=mouse?"mouse":act?"act":"guide";
        if(text){
          selecting.current=true;
          const choice=await invoke<{route:Route}>("pilot_request",{command:{action:"route",text},epoch:current.epoch});
          if(!live())return;
          if(document.hidden){await stop();return;}
          selecting.current=false;
          route=choice.route;
          if(!["guide","act","mouse","locate","explain"].includes(route))throw "Pilot couldn't choose safely. Please rephrase.";
        }
        image=route==="locate" || route==="explain";
        const action=route==="act" || route==="mouse";
        const pointer=route==="mouse";
        if(action && current.history?.uncertain)throw "Check the previous outcome before reopening Pilot for a new action.";
        if(action && !current.control)throw "Desktop control is disabled. Ask for instructions instead.";
        if(image && !current.vision)throw "Window vision is disabled. Enable it at launch to review an image.";
        setVisual(image);
        setAct(action);
        setMouse(pointer);
        hasRun.current=true;
        if(image){
          setStepKind("capture");
          status("Requesting a local preview…");
          const frame=await send({action:"capture"});
          if(!live())return;
          if(document.hidden){await stop();return;}
          if(!frame.preview)throw "No image available. Nothing was sent.";
          setReply(frame);
          setStepKind("explain");
          status("Review the image before sharing it.");
          // This asks Rust to present the transmission decision. Only the user can approve.
          next=await send({action:route,text});
        }else{
          status(pointer && current.chrome?"Checking Chrome. I’ll ask before moving the real mouse.":action && current.chrome?"Using the paired extension. Review permissions in the main J.A.R.V.I.S. window.":
            pointer?"Checking for a safe mouse target…":action?"Preparing action review…":"Requesting guidance…");
          next=await send(pointer?{action:"mouse",text}:{action:"ask",act:action,text});
        }
      }else{
        next=await send(command);
      }
      if(!live()) return;
      if(next.pilot) setInfo(current=>current && {...current,history:next.pilot!});
      setReply(next);
      status(next.message);
    } catch(reason) {
      if(!mounted.current || generation.current!==version) return;
      setReply(undefined);
      if(command.action==="ask") setDraft(command.text);
      if(image){
        await stop("");
        if(mounted.current)fail(typeof reason==="string"?reason:"Visual guide stopped. The image was discarded.");
        return;
      }
      status("");
      fail(typeof reason==="string"?reason:"Request interrupted. Check the window before trying again.");
      await refresh(version);
    } finally {
      if(mounted.current && generation.current===version) {
        active.current=null;
        selecting.current=false;
        setBusy(false);
        setActing(false);
        point(undefined);
        setReview(undefined);
      }
    }
  }
  useEffect(()=>{
    if(!preview)return;
    const expire=window.setTimeout(()=>void stop("Preview expired. Request a new one to continue."),90_000);
    return ()=>window.clearTimeout(expire);
  },[preview]);

  const tick=useEffectEvent(()=>{ if (!document.hidden) void request({action:"tick"}); });
  const hide=useEffectEvent(()=>{ if (document.hidden) void stop(); });
  useEffect(()=>{
    if(!watching && !visual && !choosing && !busy) return;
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
    if(preview)setReply(undefined);
    setReview(undefined);
    status(allow?"Checking your decision…":"Declining request…");
    void invoke("guide_decide",{id:review.id,allow}).catch(()=>{
      if (version===generation.current) void stop();
    });
  }
  function panel(mode:string) {
    void invoke("ink_board",{mode}).catch(()=>fail("Could not move the panel. Try dragging the header."));
  }
  const phase=review?"approval":error?"error":stage==="processing"?"thinking":stage ??
    (acting?"executing":busy?"thinking":paused?"cancelled":"idle");
  const label=review?"Waiting for approval":stage==="listening"?"Listening":stage==="processing"?"Transcribing":
    stopping?"Pausing":stage==="connecting"?"Connecting":error?"Blocked":choosing?"Choosing":preview?"Review image":acting?"Acting":busy?"Thinking":
    history?.uncertain?"Check outcome":paused?"Paused":watching?"Guiding":verified?"Verified":"Ready";
  const help=!info?"Checking availability…":!info.inspection?"Enable system details and UI inspection at launch.":
    !info.target?info.shortcut?"Choose a window, then use "+info.shortcut+" over the app you want.":"Set a Pilot shortcut in Settings.":
    "Tell me what you want to do. I’ll ask before inspecting, sharing an image or taking action.";
  const picture=preview&&<button type="button" className="pilot-preview" aria-label="Enlarge local preview" aria-pressed={zoom} onClick={()=>setZoom(!zoom)}><img alt="Local window preview" src={preview}/></button>;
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
        <strong id="pilot-review">{review.action?(mouse?"Confirm mouse move and click":"Confirm exact action"):mouse && info?.chrome?"Allow Chrome access for this session?":stepKind==="explain"?"Review image transmission":stepKind==="capture"?"Review local access":"Allow read-only inspection?"}</strong>
        {picture}
        <p id="pilot-preview">{review.preview}</p>
      </div>:<>
        {picture}
        {partial&&<p className="pilot-partial"><b>Draft · </b>{partial}</p>}
        {!!reply?.step&&<strong>{reply.step}</strong>}
        {!!reply?.equation&&<p>{reply.equation}</p>}
        {error&&<p role="alert">{error}</p>}
        {!error&&!partial&&(message && message===reply?.message?<PilotReply text={message}/>:<p aria-live="polite">{message||help}</p>)}
        {paused && !!history?.verified.length && !details && <p className="pilot-recent">{history.verified.at(-1)}</p>}
        {!details && !!history?.pending.length && <p>{history.stale_tail?"Earlier plan":"Remaining"} · {history.pending.join(" · ")}</p>}
        {act&&history&&history.incomplete>0&&!history.uncertain&&<p className="pilot-warning">Only part of the sequence was verified. Check the app and enter a revised request.</p>}
        {history?.uncertain&&<p className="pilot-warning">Check the outcome in the app. Reopen Pilot before acting.</p>}
        {info&&!info.emergency&&!details&&<p className="pilot-warning">Stop shortcut unavailable. Use Stop or check Settings.</p>}
        {details&&<Details history={history} emergency={info?.emergency}/>}
      </>}
    </div>
    {choosing?<div className="pilot-decide">
      <button onClick={()=>void stop()}>Cancel</button>
      {candidate?.label && <button className="primary" onClick={()=>void pick(candidate.id)}>Use window</button>}
    </div>:review?<div className="pilot-decide">
      <button autoFocus onClick={()=>decide(false)}>Deny</button>
      <ReleaseApproval key={review.id} label={mouse && review.action?"Approve click":mouse && info?.chrome?"Approve for session":"Approve once"} approve={()=>decide(true)}/>
    </div>:<>
      <div className="pilot-actions">
        {page?<><button disabled={page[0]===0||busy} onClick={()=>void request({action:"slide",index:page[0]-1})}>Previous</button>
          <small>Estimate · {page[0]+1} / {page[1]}</small>
          <button disabled={page[0]+1===page[1]||busy} onClick={()=>void request({action:"slide",index:page[0]+1})}>Next</button></>:
          <small>{stage?"Gemini Live · review before sending":busy||watching?"Hold the orb to interrupt":"Sends your prompt to ChatGPT"}</small>}
        {watching&&!page&&<button disabled={busy} onClick={()=>void request({action:"skip"})}><SkipForward/>Skip</button>}
        {!!resume&&!draft.trim()&&!stage&&<button onClick={()=>void request({action:"ask",text:""})}><Play/>Resume</button>}
      </div>
    </>}
      <form hidden={choosing} onSubmit={e=>{
        e.preventDefault();
        if(!blocked && !composing.current && draft.trim()) void request({action:"ask",text:draft.trim()});
      }}>
        <input aria-label="Pilot prompt" placeholder={paused?"Revise your request…":"What should I do?"}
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
          title="Send your prompt to ChatGPT"
          disabled={!available||blocked||!!stage||!draft.trim()}><ArrowUp/></button>
      </form>
  </main>;
}
