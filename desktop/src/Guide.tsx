import { ReleaseApproval } from "./ReleaseApproval";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ArrowUp, ChevronLeft, ChevronRight, Eye, GripHorizontal, MoveHorizontal, Pause, Play, RotateCcw, SkipForward, Square, Trash2, X, Volume2 } from "lucide-react";
import { Dictation } from "./Dictation";
import { GlassOrb } from "./GlassOrb";
import { Formula } from "./MathView";
import { Sketch, type Mark } from "./Sketch";
import { useOverlayDisplay } from "./lib/display";
import "./Guide.css";

type Point=[number,number];
type Rect=[number,number,number,number];
export function screenBox([x,y]:Point,scale:number,a:Point,b:Point):Rect {
  const l=Math.floor(Math.min(a[0],b[0])*scale), t=Math.floor(Math.min(a[1],b[1])*scale);
  return [x+l,y+t,Math.ceil(Math.max(a[0],b[0])*scale)-l,Math.ceil(Math.max(a[1],b[1])*scale)-t];
}
export function smooth(p:Point[]){
  let d="M"+p[0].join(" ");
  for(let i=1;i<p.length-1;i++){
    const [x,y]=p[i],next=p[i+1];
    d+=" Q"+x+" "+y+" "+(x+next[0])/2+" "+(y+next[1])/2;
  }
  return d+" L"+p[p.length-1].join(" ");
}
export type Selection={mode:"inspect"|"crop";intro?:{question:string;review:boolean};a?:Point;b?:Point;scale:number};
type WorkedStep={page:[number,number];step:string;equation:string;message:string};
type Result={message:string;control?:boolean;pending?:string[];watching:boolean;finished:boolean;preview:string|null} & (WorkedStep | {page?:null;step?:string});
type Notice={kind:"guide_approval";id:string;preview:string}|{kind:"dismiss"|"guide_ended"};
export function Guide({selection,close}:{selection:Selection;close:()=>void}){
  const [review,ask]=useState<{id:string;preview:string}>();
  const decided=useRef("");
  const [status,set]=useState("Preparing local review…");
  const visual=selection.mode==="crop";
  const [control,enableControl]=useState(false);
  const [objective,remember]=useState(false);
  const [following,follow]=useState(false);
  const [label,setLabel]=useState("");
  const [finding,find]=useState(false);
  const [dictating,mic]=useState(false);
  const [micError,error]=useState("");
  const [acting,act]=useState(false);
  const recordingNow=useRef(false),approved=useRef(false);
  const receipt=useRef("");
  const [text,type]=useState(selection.intro?.review?selection.intro.question:visual?"Explain this step by step.":selection.a?"What does this do?":"");
  const [work,setWork]=useState<WorkedStep>();
  const page=work?.page;
  const [explained,reveal]=useState(false);
  const {theme,reduced}=useOverlayDisplay();
  const [instruction,setInstruction]=useState("");
  const [auto,autoplay]=useState(false);
  const [photo,preview]=useState<string|null>(null);
  const [busy,working]=useState(true);
  const [checking,check]=useState(false);
  const [readyToAsk,allowQuestions]=useState(false);
  const [playing,play]=useState(false);
  const [paused,pause]=useState(false);
  const [read,speak]=useState(false);
  const [ended,end]=useState(false);
  const [moveError,setMoveError]=useState(false);
  const content=useRef<HTMLElement>(null);
  useEffect(()=>{
    if(content.current)content.current.scrollTop=0;
  },[review?.id,status,instruction,work]);
  const mounted=useRef(true),active=useRef(""),last=useRef(""),held=useRef(false);
  const pendingSlide=useRef<number | undefined>(undefined);
  const dock=(mode:string)=>invoke<Point>("ink_board",{mode,selection:mode==="dock" && selection.a && selection.b
    ?screenBox([0,0],selection.scale,selection.a,selection.b):null});
  const uttering=useRef<SpeechSynthesisUtterance|null>(null);
  const [speaking,narrate]=useState(false);
  const cancelSpeech=()=>{
    uttering.current=null;narrate(false);window.speechSynthesis?.cancel();
  };
  function voice(line:string){
    cancelSpeech();
    if(recordingNow.current||!mounted.current||document.hidden)return;
    const local=window.speechSynthesis?.getVoices().find(v=>v.localService && v.lang.startsWith("en"));
    if(!local){speak(false);return;}
    const utterance=new SpeechSynthesisUtterance(line);
    utterance.voice=local;
    uttering.current=utterance;
    narrate(true);
    utterance.onend=utterance.onerror=()=>{
      if(uttering.current===utterance){uttering.current=null;narrate(false);}
    };
    window.speechSynthesis.speak(utterance);
  }
  function fail(e:unknown){
    void invoke("hide_pointer").catch(()=>{});
    set(typeof e==="string"?e:"Could not start the guide. Check the drawing shortcut and window.");
    setInstruction("");pendingSlide.current=undefined;setWork(undefined);play(false);preview(null);pause(false);working(false);ask(undefined);cancelSpeech();
  }
  function navigate(index:number){
    autoplay(false);
    // Accept one navigation click during a safety check. A failed check drops it.
    if(active.current==="tick")pendingSlide.current??=index;
    else void request("slide",{index});
  }
  async function request(action:string,fields:Record<string,unknown>={}){
    if(active.current||!mounted.current||(recordingNow.current&&action!=="discard"))return;
    active.current=action;
    if(action==="propose" || action==="ask")follow(false);
    if(action==="locate")remember(false);
    if(action!=="tick")working(true);
    else if(!visual)check(true);
    let next:number|undefined;
    try{
      if(action==="propose"){
        approved.current=false;receipt.current="";
        play(false);cancelSpeech();act(true);setInstruction("");set("Preparing an exact action for review…");
        remember(false);
      }
      const r=action==="propose"?await invoke<Result>("propose_control",fields):
        await invoke<Result>("guide_request",{command:{action,...fields}});
      if(!mounted.current)return;
      if(action==="propose"){
        receipt.current=r.message;approved.current=false;
        if(r.pending?.length && !r.finished){follow(true);remember(true);}
      }
      if(action!=="tick"){
        setWork(r.page?r:undefined);
        reveal(reduced);
      }
      if((held.current && action==="tick")||document.hidden){
        void invoke("hide_pointer");if(r.watching){held.current=true;pause(true);play(true);}return;
      }
      if(!r.page && r.message){
        const line=r.step?r.step+" "+r.message:r.message;
        if(action!=="tick" || line!==last.current){
          last.current=line;
          setInstruction(r.step??"");
          set(r.message);
          if(read&&action!=="propose")voice(line);
        }
      }
      if(action==="inspect"||action==="crop")allowQuestions(true);
      if(action==="inspect")enableControl(!!r.control);
      if(action==="ask"&&!visual)remember(!r.finished);
      if(action==="propose"||action==="ask")type("");
      if(r.finished)remember(false);
      play(r.watching);
      preview(r.preview);
      held.current=false;pause(false);
      if(action==="tick"&&r.page&&r.watching)next=pendingSlide.current;
      if(next===undefined)return true;
    }catch(e){if(mounted.current)fail(approved.current?"Action interrupted. An action may have occurred. Check the window before retrying.":e);}
    finally{active.current="";pendingSlide.current=undefined;working(false);check(false);act(false);}
    if(next!==undefined)void request("slide",{index:next});
  }
  useEffect(()=>{
    mounted.current=true;
    const ready=listen<Notice>("guide-status",({payload})=>{
      if(!mounted.current || (payload.kind==="guide_approval" && payload.id===decided.current))return;
      if(payload.kind==="guide_ended"){
        mounted.current=false;end(true);
        fail(approved.current?"Guide stopped. An action may have occurred. Check the window before retrying.":receipt.current||"Guide ended. Close and summon again to start a new session.");
      }else ask(payload.kind==="guide_approval"?payload:undefined);
    });
    void ready.then(async()=>{
      if(!mounted.current)return;
      const origin=await dock("dock");
      if(selection.scale!==window.devicePixelRatio)throw "Display scale changed. Please reselect.";
      const area=selection.a && selection.b ? screenBox(origin,selection.scale,selection.a,selection.b):null;
      const ok=await request(selection.mode,{area});
      if(ok&&mounted.current&&!document.hidden&&selection.intro&&!selection.intro.review){
        await request("ask",{text:selection.intro.question,image:false});
      }
    }).catch(fail);
    return ()=>{mounted.current=false;cancelSpeech();void ready.then(f=>f()).catch(()=>{});};
  },[]);
  useEffect(()=>{
    if(!playing || paused || ended)return;
    const hide=()=>{
      if(!document.hidden)return;
      held.current=true;pause(true);cancelSpeech();void invoke("hide_pointer");
    };
    document.addEventListener("visibilitychange",hide);
    const timer=window.setInterval(()=>{if(!document.hidden&&!held.current)void request("tick");},650);
    return ()=>{window.clearInterval(timer);document.removeEventListener("visibilitychange",hide);};
  },[playing,paused,ended,read]);
  useEffect(()=>{
    if(!photo)return;
    const timer=window.setTimeout(()=>{preview(null);void request("discard");set("Preview expired. Reselect the area.");},90000);
    return ()=>window.clearTimeout(timer);
  },[photo]);
  useEffect(()=>{
    if(!work || paused || ended || explained)return;
    if(reduced){reveal(true);return;}
    const timer=window.setTimeout(()=>reveal(true),1500);
    return ()=>window.clearTimeout(timer);
  },[work,paused,ended,explained,reduced]);
  useEffect(()=>{
    if(!work || !explained || paused || !read)return;
    voice(work.step+". "+work.message);
    return cancelSpeech;
  },[work,explained,paused,read]);
  useEffect(()=>{
    if(!work || !explained || !auto || paused || ended)return;
    const [index,total]=work.page;
    if(index+1>=total)return;
    let timer:number;
    const advance=()=>{
      if(document.hidden||held.current)return;
      if(active.current||uttering.current){timer=window.setTimeout(advance,250);return;}
      void request("slide",{index:index+1});
    };
    timer=window.setTimeout(advance,Math.max(5800,Math.min(24000,(work.step.length+work.message.length)*70)));
    return ()=>window.clearTimeout(timer);
  },[work,explained,auto,paused,ended,read]);
  function decide(allow:boolean){
    if(!review || decided.current===review.id)return;
    decided.current=review.id;
    ask(undefined);
    if(acting)approved.current=allow;
    if(acting)set(allow?"Waiting for the action result…":"Declining action…");
    void invoke("guide_decide",{id:review.id,allow}).catch(fail);
  }
  const spoken = instruction ? instruction+" "+status : status;
  const mode = visual ? "Circle & explain" : acting?"Action review":"Live guide";
  function recording(on:boolean){
    recordingNow.current=on;
    mic(on);
    if(on){
      cancelSpeech();speak(false);autoplay(false);pendingSlide.current=undefined;
      if(playing){held.current=true;pause(true);void invoke("hide_pointer");}
    }
  }
  return <main className="live-guide" data-theme={theme} data-reduced={reduced}
    role={review?"alertdialog":undefined} aria-label={review?"Window access":mode}
    aria-describedby={review?"guide-permission":undefined}>
    <header onMouseDown={e=>{
      if(e.button!==0 || (e.target as Element).closest("button:not(.guide-grip)"))return;
      e.preventDefault();
      setMoveError(false);
      void dock("drag").catch(()=>setMoveError(true));
    }}>
      <GlassOrb phase={busy?"thinking":speaking?"speaking":"idle"} reduced={reduced} quiet/>
      <b>{review?"Awaiting approval":speaking?"Speaking":paused&&!dictating?"Paused":page?"Step "+(page[0]+1)+" of "+page[1]:mode}</b>
      <button className="guide-grip" title="Drag anywhere on this header to move the guide" aria-label="Drag guide"><GripHorizontal/></button>
      <button title="Switch side" aria-label="Switch side" onClick={()=>void dock("move")}><MoveHorizontal/></button>
      <button title="Close guide" aria-label="Close guide" onClick={close}><X/></button>
      {page && <span className="guide-progress" aria-hidden="true" style={{transform:"scaleX("+((page[0]+1)/page[1])+")"}}/>}
    </header>
    <section ref={content} className="guide-content" tabIndex={0} aria-label="Guide details">
      {micError&&<small role="alert">{micError}</small>}
      {moveError&&<small role="alert">Couldn’t move the guide. Try dragging the title again.</small>}
      {photo && !review && <img alt="Local crop for review" src={photo}/>}
      {review?<div className="guide-review">
        <h2>{acting?"Confirm exact action":"Approval needed"}</h2><p id="guide-permission">{review.preview}</p>
      </div>:work?<article key={page?.[0]} className="worked-step" aria-live="polite">
        <h2>{work.step}</h2>
        {work.equation&&<Formula text={work.equation} ink="mint"/>}
        {explained&&<div className="step-reason"><b>Why this works</b><p>{work.message}</p></div>}
      </article>:<div role="status">
        {instruction&&<h2 key={instruction}>{instruction}</h2>}
        <p>{status}</p>
      </div>}
      {review && photo && <img alt="Local crop for review" src={photo}/>}
      {!review&&!ended&&readyToAsk&&!visual&&!selection.a&&!playing&&
        <div className="guide-local">
          <button disabled={busy||dictating} onClick={()=>void request("changes")}>What changed?</button>
          {!following&&<button disabled={busy||dictating} aria-expanded={finding} onClick={()=>find(!finding)}>Find a control</button>}
          {!following&&finding&&<form onSubmit={event=>{
            event.preventDefault();
            if(label.trim())void request("locate",{label:label.trim()});
          }}>
            <input autoFocus maxLength={128} disabled={busy||dictating} value={label}
              placeholder="Exact control label" aria-label="Exact control label"
              onChange={event=>setLabel(event.target.value)}/>
            <button disabled={!label.trim()||busy||dictating}>Find</button>
          </form>}
          <small>Checks this window locally. No clicks or screenshots.</small>
        </div>
      }
      {!readyToAsk&&!review&&!busy&&!ended&&<small>Close and use the drawing shortcut again on the intended app.</small>}
      {!review && !ended && readyToAsk && <small className="guide-note">
        {photo?"Sharing this crop with ChatGPT requires separate approval.":visual?"Visual suggestion only · No verified control":control?"Read-only guidance · Review action requests a separate confirmation.":"Read-only guidance · Actions need --allow-ui-control at launch."}
      </small>}
    </section>
    {review ? <div key={review.id} className="guide-controls guide-decision">
      <button autoFocus onClick={()=>decide(false)}>Deny</button>
      <ReleaseApproval label="Approve" approve={()=>decide(true)}/>
    </div> : !ended && readyToAsk && <div className="guide-controls" data-crop={!!photo}>
      <div className="guide-actions">
        {page&&<>
          <button disabled={busy||dictating||!page[0]} onClick={()=>navigate(page[0]-1)} title="Back" aria-label="Back"><ChevronLeft/><span>Back</span></button>
          {page[0]+1<page[1]&&<button disabled={dictating} onClick={()=>autoplay(!auto)} title={auto?"Pause":"Play"} aria-label={auto?"Pause":"Play"}>
            {auto?<Pause/>:<Play/>}<span>{auto?"Pause":"Play"}</span>
          </button>}
          {paused&&<button disabled={dictating} title="Show" aria-label="Show" onClick={()=>{held.current=false;pause(false)}}><Eye/><span>Show</span></button>}
        </>}
        {playing&&!page&&<>
          <button disabled={dictating} title={paused?"Resume":"Pause"} aria-label={paused?"Resume":"Pause"} onClick={()=>{cancelSpeech();held.current=!paused;pause(!paused);void invoke("hide_pointer");}}>
            {paused?<Play/>:<Pause/>}<span>{paused?"Resume":"Pause"}</span>
          </button>
          <button disabled={dictating} title="Repeat" aria-label="Repeat" onClick={()=>voice(spoken)}><RotateCcw/><span>Repeat</span></button>
          <button title="Skip" aria-label="Skip" disabled={dictating||busy||checking} onClick={()=>void request("skip")}><SkipForward/><span>Skip</span></button>
          <button title="End guide" aria-label="End guide" onClick={close}><Square/><span>End</span></button>
        </>}
        {(!playing||page)&&<button disabled={dictating} aria-pressed={read} aria-label={page?"Listen":"Read aloud"} title={page?"Listen":"Read aloud"}
          onClick={()=>{speak(!read);if(read)cancelSpeech();else if(!page)voice(spoken)}}>
          <Volume2/><span>{page?"Listen":"Read aloud"}</span>
        </button>}
        {speaking&&<button title="Stop speaking" aria-label="Stop speaking" onClick={()=>{cancelSpeech();speak(false);autoplay(false);}}><Square/><span>Stop speaking</span></button>}
        {control&&!visual&&<button aria-label={following&&!text.trim()?"Review next action":"Review action"} title="Review an action in the inspected window" className="review-action"
          disabled={busy||dictating||checking||(!text.trim()&&!objective)}
          onClick={()=>void request("propose",{text:text.trim()})}>{following&&!text.trim()?"Review next action":"Review action"}</button>}
        {photo&&<button title="Discard crop" aria-label="Discard" onClick={close}><Trash2/><span>Discard</span></button>}
        {page&&<button className="primary" disabled={busy||dictating} onClick={()=>navigate((page[0]+1)%page[1])}>
          {page[0]+1<page[1]?<>Next<ChevronRight/></>:<>Replay<RotateCcw/></>}
        </button>}
      </div>
      {(!visual||photo)&&<form onSubmit={e=>{e.preventDefault();if(text.trim()&&!busy&&!checking&&!dictating)void request("ask",{text:text.trim(),image:!!photo})}}>
        <input autoFocus disabled={dictating||busy} maxLength={600} placeholder="Ask a question" title="Type or press Win + H to dictate" aria-label="Ask about this app" value={text} onChange={e=>type(e.target.value)}/>
        <Dictation disabled={busy||checking} onState={recording} onDraft={draft=>{
          if(draft.length>600)error("Dictation too long. Try a shorter question.");
          else type(draft);
        }} onError={error}/>
        <button type="submit" className="primary" disabled={dictating||busy||checking||!text.trim()} aria-label={photo?"Review sending crop":"Ask ChatGPT"}>{photo?"Send & draw":<ArrowUp/>}</button>
      </form>}
    </div>}
  </main>;
}

export function Pointer(){
  const {theme,reduced}=useOverlayDisplay();
  const [drawing,set]=useState<{marks:Mark[];revision:number}>();
  const [visible,show]=useState(!document.hidden);
  useEffect(()=>{
    let version=0,alive=true;
    async function refresh(){
      const id=++version;
      const next=await invoke<Mark[]>("pointer_ink").catch(()=>undefined);
      if(alive&&id===version)set(next && {marks:next,revision:id});
    }
    const visibility=()=>show(!document.hidden);
    document.addEventListener("visibilitychange",visibility);
    const ready=listen("pointer-changed",refresh);
    void ready.then(()=>{if(alive)void refresh();});
    return ()=>{
      alive=false;
      document.removeEventListener("visibilitychange",visibility);
      void ready.then(off=>off());
    };
  },[]);
  if(!drawing)return null;
  const {marks,revision}=drawing;
  const style={inset:20/window.devicePixelRatio};
  if(!marks.length)return <div key={revision} aria-hidden="true" className="live-pointer" data-theme={theme}
    data-reduced={reduced} data-paused={!visible} style={style}>
    <svg viewBox="0 0 18 18" style={{height:Math.min(18,style.inset)}} fill="none" stroke="currentColor"
      strokeLinecap="round" strokeLinejoin="round" strokeWidth="3">
      <path d="M9 2V15M3 9L9 15L15 9" pathLength="1"/>
    </svg>
  </div>;
  return <div aria-hidden="true" className="live-strokes" style={style}>
    <Sketch key={revision} steps={[{label:"Selection",caption:"",marks}]} index={0} playing={visible}
      animate={!reduced} fit/>
  </div>;
}
