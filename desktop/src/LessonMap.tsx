import { useRef, useState } from "react";
import { Minus, Plus } from "lucide-react";
import type { Diagram } from "./Diagram";

export type Branch = {index:number;leaf?:number;closed?:boolean};

export function Branches({diagram,branch,choose}:{diagram:Diagram;branch:Branch;choose:(b:Branch)=>void}) {
  const [zoom,setZoom]=useState(100);
  const buttons=useRef<(HTMLButtonElement|null)[]>([]);
  const drag=useRef<{x:number;y:number} | null>(null);
  const {index,closed}=branch;
  function focus(i:number) {
    choose({index:i});
    buttons.current[i]?.focus();
  }
  return <div className="branch-map">
    <div className="map-zoom">
      <button aria-label="Zoom out" disabled={zoom<=70} onClick={()=>setZoom(zoom-15)}><Minus/></button>
      <button aria-label="Reset zoom" onClick={()=>setZoom(100)}>{zoom}%</button>
      <button aria-label="Zoom in" disabled={zoom>=160} onClick={()=>setZoom(zoom+15)}><Plus/></button>
    </div>
    <div className="map-viewport" role="group" aria-label="Mind map. Use up and down for branches, right to expand, left to collapse."
      onPointerDown={e=>{
        if(e.button!==0 || e.pointerType!=="mouse" || (e.target as Element).closest("button")) return;
        drag.current={x:e.clientX+e.currentTarget.scrollLeft,y:e.clientY+e.currentTarget.scrollTop};
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={e=>{
        if(!drag.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
        e.currentTarget.scrollLeft=drag.current.x-e.clientX;
        e.currentTarget.scrollTop=drag.current.y-e.clientY;
      }}
      onLostPointerCapture={()=>drag.current=null}>
      <div className="map-tree" style={{zoom:zoom/100}}>
        <b>{diagram.title}</b>
        <div className="map-branches">
          {diagram.steps.map((s,i)=>{
            const open=i===index && !closed;
            return <div key={i} className="map-branch" onKeyDown={e=>{
              if(e.key==="ArrowUp") focus(Math.max(0,i-1));
              else if(e.key==="ArrowDown") focus(Math.min(diagram.steps.length-1,i+1));
              else if(e.key==="ArrowLeft") {choose({index:i,closed:true});buttons.current[i]?.focus();}
              else if(e.key==="ArrowRight") {
                if(open) e.currentTarget.querySelector<HTMLButtonElement>(".leaves button")?.focus();
                else choose({index:i});
              } else return;
              e.preventDefault();
            }}>
              <button ref={node=>{buttons.current[i]=node;}} aria-expanded={open}
                aria-pressed={index===i && branch.leaf===undefined}
                onClick={()=>choose({index:i,closed:open})}>{s.label}</button>
              {open && <div className="leaves">{s.marks?.map((m,j)=>
                <button key={j} aria-pressed={branch.leaf===j} onClick={()=>choose({index:i,leaf:j})}>{m.text}</button>
              )}</div>}
            </div>;
          })}
        </div>
      </div>
    </div>
  </div>;
}
