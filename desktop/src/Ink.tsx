import { memo, useEffect, useRef, useState, type PointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowUpRight, Highlighter, Pencil, Trash2, Undo2, X, Target, Play, ArrowDownUp, Circle, Square, Scan, ScanLine, MousePointer2 } from "lucide-react";
import { useOverlayDisplay } from "./lib/display";
import type { Attachment } from "./attachments";
import { checkAttachmentBatch } from "./attachments";
import { inks } from "./Sketch";
import "./Ink.css";
import { Guide, smooth, type Selection } from "./Guide";
import { GlassOrb } from "./GlassOrb";

type Point = [number,number];
const tools = {Pen:Pencil, Arrow:ArrowUpRight, Highlight:Highlighter, Target};
type Stroke = {tool:keyof typeof tools; color:string; points:Point[]};

const Trail = memo(function Trail({stroke}:{stroke:Stroke}) {
  const {tool,color,points}=stroke;
  const [x,y]=points[0], [u,v]=points[points.length-1];
  if(tool==="Arrow"){
    const angle=Math.atan2(v-y,u-x);
    return <g stroke={color} strokeWidth="4">
      <line x1={x} y1={y} x2={u} y2={v}/>
      <path d="M-16 -9 L0 0 L-16 9" transform={`translate(${u} ${v}) rotate(${angle*180/Math.PI})`}/>
    </g>;
  }
  return <path d={smooth(points)} stroke={color}
    strokeWidth={tool==="Highlight"?26:3.5} opacity={tool==="Highlight" ? .45:1}/>;
});

function closeInk() {void invoke("close_ink").catch(()=>window.close());}

export function InkWindow(){
  const {theme,reduced}=useOverlayDisplay();
  const [mode,mark]=useState<"circle"|"rectangle"|"explain">();
  const loop=useRef<[Point,Point]|null>(null);
  const [tiny,warn]=useState(false);
  function extend([x,y]:Point){
    if(!loop.current)return;
    const [[l,t],[r,b]]=loop.current;
    loop.current=[[Math.min(l,x),Math.min(t,y)],[Math.max(r,x),Math.max(b,y)]];
    resize(loop.current);
  }
  const [box,resize]=useState<[Point,Point]>();
  const [selected,confirmSelection]=useState(false);
  const [selection,guide]=useState<Selection>();
  const [live,enable]=useState(false);
  const [summon,at]=useState<Point>();
  useEffect(()=>{
    let mounted=true;
    void invoke<Point>("ink_board",{mode:"summon"}).then(([x,y])=>{
      if(mounted)at([x/window.devicePixelRatio,y/window.devicePixelRatio]);
    }).catch(()=>{});
    const timer=window.setTimeout(()=>at(undefined),1700);
    return ()=>{mounted=false;window.clearTimeout(timer);};
  },[]);
  useEffect(()=>{
    void invoke<boolean>("ink_external").then(async available=>{
      enable(available);
      if(!available)return;
      mark("explain");
      const intro=await invoke<Selection["intro"]>("guide_intro");
      if(intro?.question)guide({mode:"inspect",scale:window.devicePixelRatio,intro});
    }).catch(()=>{});
  },[]);
  const [tool,choose]=useState<Stroke["tool"]>("Pen");
  const [color,tint]=useState<string>(inks.mint);
  const [strokes,set]=useState<Stroke[]>([]);
  const [step,advance]=useState<number|null>(null);
  const [bottom,move]=useState(false);
  const pointer=useRef<number|null>(null);
  const targets=strokes.filter(s=>s.tool==="Target");
  const running=step!==null;
  const selecting=mode==="circle"||mode==="rectangle";
  const undo=()=>set(list=>list.slice(0,-1));
  useEffect(()=>{
    function key(e:KeyboardEvent){
      if(e.key==="Escape") closeInk();
      if(e.ctrlKey && e.key==="z" && !running) undo();
    }
    window.addEventListener("keydown",key);
    return ()=>window.removeEventListener("keydown",key);
  },[running]);
  if(selection)return <Guide selection={selection} close={closeInk}/>;
  const bounds=box && [Math.min(box[0][0],box[1][0]),Math.min(box[0][1],box[1][1]),Math.abs(box[1][0]-box[0][0]),Math.abs(box[1][1]-box[0][1])];
  return <main className="ink-board" data-theme={theme} data-reduced={reduced}>
    {summon&&!mode&&!strokes.length&&<div className="ink-summon" aria-hidden="true"
      style={{left:Math.max(0,Math.min(window.innerWidth-64,summon[0]+16)),top:Math.max(0,Math.min(window.innerHeight-64,summon[1]-64))}}>
      <GlassOrb phase="idle" reduced={reduced} quiet/>
    </div>}
    <svg aria-label="Desktop drawing surface" onPointerDown={e=>{
      if(running || e.button!==0 || pointer.current!==null || strokes.length>=120) return;
      pointer.current=e.pointerId;
      e.currentTarget.setPointerCapture(e.pointerId);
      const point:Point=[e.clientX,e.clientY];
      if(mode==="explain"){loop.current=[point,point];warn(false);}
      if(mode){confirmSelection(false);resize([point,point]);return;}
      set(s=>[...s,{tool,color,points:[point,point]}]);
    }} onPointerMove={e=>{
      if(pointer.current!==e.pointerId) return;
      const pt:Point=[e.clientX,e.clientY];
      if(mode==="explain"){extend(pt);return;}
      if(mode){resize(s=>s?[s[0],pt]:s);return;}
      set(s=>{
        const tail=s[s.length-1];
        if (!tail || tail.points.length>=1600) return s;
        const points=tail.tool==="Arrow"?[tail.points[0],pt]:tail.tool==="Target"?[pt]:[...tail.points,pt];
        return [...s.slice(0,-1),{...tail,points}];
      });
    }} onPointerUp={e=>{
      if(pointer.current!==e.pointerId)return;
      if(selecting){confirmSelection(true);return;}
      if(mode!=="explain" || !loop.current)return;
      extend([e.clientX,e.clientY]);
      const [a,b]=loop.current,scale=window.devicePixelRatio;
      loop.current=null;pointer.current=null;resize(undefined);
      if((b[0]-a[0])*scale<32||(b[1]-a[1])*scale<32){warn(true);return;}
      guide({mode:"crop",a,b,scale});
    }} onLostPointerCapture={()=>{pointer.current=null;if(loop.current){loop.current=null;resize(undefined);}}}
      fill="none" strokeLinecap="round" strokeLinejoin="round">
      {bounds && mode==="explain" && <rect className="crop-edge" x={bounds[0]} y={bounds[1]} width={bounds[2]} height={bounds[3]}/>}
      {bounds && (mode!=="rectangle"?<ellipse className="guide-selection" data-selected={selected} cx={bounds[0]+bounds[2]/2} cy={bounds[1]+bounds[3]/2} rx={bounds[2]/2} ry={bounds[3]/2}/>:<rect className="guide-selection" data-selected={selected} x={bounds[0]} y={bounds[1]} width={bounds[2]} height={bounds[3]}/>)}
      {strokes.map((s,i)=>s.tool!=="Target"&&<Trail stroke={s} key={i}/>)}
    </svg>
    {targets.map(({points:[[x,y]],color},i)=>running && i!==step ? null :
      <button key={i} className="ink-target" disabled={!running} aria-label={"Target "+(i+1)}
        style={{left:x,top:y,color}} onClick={()=>advance(i+1)}>{i+1}</button>)}
    <div className="ink-tools" data-bottom={bottom} role="group" aria-label="Desktop ink">
      <div className="ink-row">
        {running ? <button onClick={()=>advance(null)}><Pencil/>Edit guide</button> : live ? <>
          <button aria-pressed={mode==="explain"} onClick={()=>{mark("explain");resize(undefined);warn(false)}}>
            <ScanLine/>Circle &amp; explain
          </button>
          <button onClick={()=>guide({mode:"inspect",a:box?.[0],b:box?.[1],scale:window.devicePixelRatio})}>
            <MousePointer2/>{box?"Ask about control":"Guide this app"}
          </button>
          <span className="ink-divider"/>
          <button aria-pressed={selecting} onClick={()=>{mark("circle");resize(undefined)}}>
            <Scan/>Select
          </button>
          <button aria-pressed={!mode} onClick={()=>{mark(undefined);resize(undefined)}}>
            <Pencil/>Draw
          </button>
        </> : <b>Desktop ink</b>}
        <span className="ink-divider"/>
        <button title="Move toolbar" aria-label="Move toolbar" onClick={()=>move(!bottom)}><ArrowDownUp/></button>
        <button title="Close (Esc)" aria-label="Close ink" onClick={closeInk}><X/></button>
      </div>
      {live && !running && selecting && <div className="ink-row ink-options">
        <button aria-pressed={mode==="circle"} onClick={()=>{mark("circle");resize(undefined)}}><Circle/>Circle</button>
        <button aria-pressed={mode==="rectangle"} onClick={()=>{mark("rectangle");resize(undefined)}}><Square/>Rectangle</button>
        {box && <>
          <button onClick={()=>guide({mode:"crop",a:box[0],b:box[1],scale:window.devicePixelRatio})}>Preview crop</button>
          <button aria-label="Clear selection" title="Clear selection" onClick={()=>resize(undefined)}><X/></button>
        </>}
      </div>}
      {!running && !mode && <div className="ink-row ink-options">
        {Object.entries(tools).map(([name,Icon])=><button title={name} aria-label={name} key={name}
          aria-pressed={tool===name} onClick={()=>choose(name as Stroke["tool"])}><Icon/></button>)}
        <span className="ink-divider"/>
        {Object.entries(inks).slice(1).map(([name,value])=><button className="ink-paint" key={name} title={name}
          aria-label={name} aria-pressed={value===color} onClick={()=>tint(value)}><i style={{background:value}}/></button>)}
        <span className="ink-divider"/>
        <button aria-label="Undo" title="Undo" onClick={undo} disabled={!strokes.length}><Undo2/></button>
        <button aria-label="Clear" title="Clear" onClick={()=>set([])} disabled={!strokes.length}><Trash2/></button>
        {!!targets.length && <button onClick={()=>advance(0)}><Play/>Guide</button>}
      </div>}
      <small>
        {running ? (step===targets.length?"Guide complete":"Click target "+(step+1)+" of "+targets.length) :
          mode==="explain" ? (tiny?"Select at least 32 × 32 pixels":"Loop or drag to preview a crop before sharing with ChatGPT") :
          selecting ? (box?"Ask uses control labels. Preview crop requires capture approval.":"Drag around a control or an area to inspect") :
          strokes.length>=120 ? "Canvas full · Undo or clear" :
          tool==="Target" ? "Place numbered targets, then press Guide" :
          live ? "Draw on screen · Ctrl+Z to undo" : "Drawing only · Use the drawing shortcut over another app for guidance"}
        <span><kbd>Esc</kbd> Close</span>
      </small>
    </div>
  </main>;
}

// Only user-supplied attachments. No desktop capture or provider request here.
function point(e:PointerEvent<HTMLCanvasElement>):Point {
  const c=e.currentTarget, b=c.getBoundingClientRect();
  return [Math.max(0,Math.min(c.width,(e.clientX-b.x)*c.width/b.width)),
          Math.max(0,Math.min(c.height,(e.clientY-b.y)*c.height/b.height))];
}

export function CircleAsk({image,onClose}:{image:Attachment;onClose:(crop?:Attachment)=>void}){
  const modal=useRef<HTMLDialogElement>(null);
  const canvas=useRef<HTMLCanvasElement>(null);
  const source=useRef<HTMLImageElement>(null);
  const drag=useRef<{id:number;from:Point} | null>(null);
  const [crop,select]=useState<number[]>();
  const [err,fail]=useState("");
  useEffect(()=>{modal.current?.showModal();},[]);
  function load(){
    const img=source.current!,c=canvas.current!;
    if(img.naturalWidth>4096 || img.naturalHeight>4096 || img.naturalWidth*img.naturalHeight>8e6){
      fail("Choose an image up to 4096 pixels per side and 8 megapixels.");return;
    }
    c.width=img.naturalWidth;c.height=img.naturalHeight;
    c.getContext("2d")!.drawImage(img,0,0);
    c.hidden=false;
  }
  function draw(e:PointerEvent<HTMLCanvasElement>){
    if(drag.current?.id!==e.pointerId) return;
    const [x,y]=drag.current.from,[u,v]=point(e);
    const a=Math.floor(Math.min(x,u)), b=Math.floor(Math.min(y,v));
    const w=Math.floor(Math.abs(x-u)), h=Math.floor(Math.abs(y-v));
    const c=e.currentTarget,g=c.getContext("2d")!;
    g.clearRect(0,0,c.width,c.height);
    g.drawImage(source.current!,0,0);
    select(undefined);
    if(w<5 || h<5) return;
    g.beginPath();g.rect(0,0,c.width,c.height);
    g.ellipse(a+w/2,b+h/2,w/2,h/2,0,0,Math.PI*2);
    g.fillStyle="#060611a0";g.fill("evenodd");
    g.strokeStyle=inks.mint;g.lineWidth=2*c.width/c.clientWidth;g.stroke();
    select([a,b,w,h]);
  }
  function apply(){
    if(!crop || drag.current) return;
    const [x,y,w,h]=crop;
    const c=document.createElement("canvas"); c.width=w;c.height=h;
    const g=c.getContext("2d")!;
    g.beginPath();g.ellipse(w/2,h/2,w/2,h/2,0,0,Math.PI*2);g.clip();
    g.drawImage(source.current!, -x,-y);
    try {
      const url=c.toDataURL("image/png");
      const result={name:"Circle.png",url,size:atob(url.split(",")[1]).length,transient:true};
      checkAttachmentBatch([result]);
      onClose(result);
    }catch{fail("Select a smaller area. The crop must fit within 2 MiB.");}
  }
  return <dialog ref={modal} className="circle-ask" aria-label="Circle and ask" onCancel={()=>onClose()}>
    <h2>Circle &amp; Ask</h2>
    <p>Drag across the area you want to share. Only the crop will be attached. Review it before sending to ChatGPT.</p>
    <img hidden ref={source} src={image.url} alt="" onLoad={load} onError={()=>fail("Could not open this image.")}/>
    <canvas ref={canvas} hidden onPointerDown={e=>{
      if(e.button!==0 || drag.current) return;
      drag.current={id:e.pointerId,from:point(e)};
      select(undefined);fail("");e.currentTarget.setPointerCapture(e.pointerId);
    }} onPointerMove={draw} onPointerUp={draw} onLostPointerCapture={()=>drag.current=null}/>
    {err && <p role="alert">{err}</p>}
    <button onClick={()=>onClose()}>Cancel</button>
    <button className="primary" disabled={!crop} onClick={apply}>Use circled area</button>
  </dialog>;
}
