import { domain, seriesTitle, type Chart, type View } from "./chartData";

export function colors(node: Element) {
  const css=getComputedStyle(node);
  const color=(key:string,fallback:string)=>css.getPropertyValue(key).trim() || fallback;
  return {background:color("--panel","#151519"),text:color("--text","#f6f5fa"),
    muted:color("--muted","#aaaab8"),inks:[color("--accent","#c6ff00"),"#71c6ff","#bc9bff",
    "#ff839b","#5edcc0","#f8c677","#e8a7eb","#b1c2cb"]};
}
type Palette=ReturnType<typeof colors>;
const face='"Space Grotesk Variable", "Segoe UI", sans-serif';
const tick=(n:number)=>Number(n.toPrecision(4)).toString();
const clean=(s:string)=>s.replace(/\s+/gu," ").trim();

function lines(ctx:CanvasRenderingContext2D, text:string, width:number) {
  const parts:string[]=[];
  let part="";
  for(const c of clean(text)) {
    if (part && ctx.measureText(part+c).width>width) {
      const cut=part.lastIndexOf(" ");
      if (cut>part.length/2) { parts.push(part.slice(0,cut)); part=part.slice(cut+1); }
      else { parts.push(part); part=""; }
    }
    part+=c;
  }
  return [...parts,part];
}

// The live canvas and the detached PNG use exactly the same plot and view.
// Export typesets the HTML title, legend and notes separately, without controls.
export function paint(canvas:HTMLCanvasElement, chart:Chart, view:View, theme:Palette, width:number, png=false) {
  const ctx=canvas.getContext("2d");
  if(!ctx) return false;
  const w=Math.max(225,Math.min(1800,Math.round(width)));
  const pad=14;
  const visible=chart.series.map((s,i)=>({...s,color:theme.inks[i]})).filter((_,i)=>!view.hidden.includes(i));
  const xs=domain(chart).slice(view.start,view.end+1);
  const lo=xs[0], hi=xs.at(-1)!;
  const samples=visible.map(s=>s.points.filter(([x])=>Number(x)>=lo && Number(x)<=hi));
  const ys=samples.flatMap(points=>points.flatMap(([,y])=>y===null?[]:[Number(y)]));
  const bars=view.type==="bar";
  let min=ys.length?Math.min(...ys):0,max=ys.length?Math.max(...ys):1;
  if (bars) {min=Math.min(0,min); max=Math.max(0,max);}
  if (min===max) {
    const extra=Math.abs(min)*.1 || 1;
    min-=extra; max+=extra;
  }
  const titleFont='600 16px '+face, bodyFont='13px '+face, tickFont='12px '+face;
  ctx.font=titleFont;
  const heading=png?lines(ctx,chart.title,w-2*pad):[];
  ctx.font=bodyFont;
  const legend=png?visible.map(s=>({color:s.color,rows:lines(ctx,seriesTitle(s),w-2*pad-18)})):[];
  const note=png?chart.notes.flatMap(n=>lines(ctx,n,w-2*pad)):[];
  const xlabel=lines(ctx,chart.x,w-2*pad);
  const ylabel=lines(ctx,chart.y,w-2*pad);
  const top=pad+heading.length*22+legend.reduce((n,s)=>n+s.rows.length*18,0)+(png?13:0)+ylabel.length*18+10;
  const height=w<460?135:195, bottom=top+height;
  const ticks=Array.from({length:5},(_,i)=>tick(min+(max-min)*i/4));
  ctx.font=tickFont;
  const left=Math.ceil(Math.max(...ticks.map(t=>ctx.measureText(t).width)))+pad+10;
  const right=w-pad-5;
  const slot=chart.labels?(right-left)/xs.length:0;
  const xPos=(x:number)=>chart.labels?left+slot*(x-lo+.5):
    (lo===hi?(left+right)/2:left+(x-lo)/(hi-lo)*(right-left));
  const yPos=(n:number)=>bottom-(n-min)/(max-min)*height;
  const labelCount=Math.max(2,Math.min(xs.length,Math.floor((right-left)/96)));
  const labels=Array.from({length:xs.length===1?1:labelCount},(_,i)=>{
    const x=xs[Math.round((xs.length-1)*i/(labelCount-1))];
    const space=(right-left)/labelCount;
    const label=chart.labels?.[x]??String(x);
    return {x:Math.min(right-space/2,Math.max(left+space/2,xPos(x))),pos:xPos(x),
      rows:lines(ctx,label,space-5)};
  });
  const below=bottom+20+16*Math.max(...labels.map(l=>l.rows.length));
  const footer=below+xlabel.length*18+8;
  const h=footer+note.length*18+pad;
  const scale=Math.min(png?2:Math.min(devicePixelRatio||1,2),4096/w,4096/h,Math.sqrt(6_000_000/(w*h)));
  canvas.width=Math.floor(w*scale);
  canvas.height=Math.floor(h*scale);
  ctx.scale(canvas.width/w,canvas.height/h);
  ctx.fillStyle=theme.background;
  ctx.fillRect(0,0,w,h);
  ctx.textBaseline="middle";
  function text(rows:string[],x:number,y:number,color:string,spacing=18) {
    ctx!.fillStyle=color;
    rows.forEach((row,i)=>ctx!.fillText(row,x,y+i*spacing));
  }
  ctx.font=titleFont;
  text(heading,pad,pad+8,theme.text,22);
  ctx.font=bodyFont;
  let cursor=pad+heading.length*22+10;
  for(const entry of legend) {
    ctx.fillStyle=entry.color;
    ctx.fillRect(pad,cursor-4,9,9);
    text(entry.rows,pad+18,cursor,theme.text);
    cursor+=entry.rows.length*18;
  }
  text(ylabel,pad,top-6-ylabel.length*18,theme.text);
  text(note,pad,footer+4,theme.muted);
  ctx.textAlign="center";
  text(xlabel,w/2,below,theme.text);
  ctx.font=tickFont;
  ctx.strokeStyle=theme.muted;
  ctx.textAlign="right";
  ticks.forEach((t,i)=>{
    const y=bottom-i*height/4;
    text([t],left-9,y,theme.muted);
    ctx.globalAlpha=.24;
    ctx.beginPath();ctx.moveTo(left,y);ctx.lineTo(right,y);ctx.stroke();
    ctx.globalAlpha=1;
  });
  ctx.textAlign="center";
  for(const label of labels) {
    ctx.beginPath();ctx.moveTo(label.pos,bottom);ctx.lineTo(label.pos,bottom+4);ctx.stroke();
    text(label.rows,label.x,bottom+15,theme.muted,16);
  }
  if (!ys.length) text(["No values in view"],(left+right)/2,top+height/2,theme.text);
  for (const [i,points] of samples.entries()) {
    ctx.strokeStyle=ctx.fillStyle=visible[i].color;
    ctx.lineWidth=2;
    const size=slot*.76/visible.length;
    let connected=false;
    ctx.beginPath();
    for (const [rawX,rawY] of points) {
      if (rawY===null) { connected=false; continue; }
      const x=xPos(Number(rawX)),y=yPos(Number(rawY));
      if (bars) ctx.fillRect(x-slot*.38+i*size,y,size*.93,yPos(0)-y);
      else if(view.type!=="scatter") {
        if (connected) ctx.lineTo(x,y); else ctx.moveTo(x,y);
        connected=true;
      }
    }
    ctx.stroke();
    if (!bars) for(const [x,y] of points) {
      if(y===null) continue;
      ctx.beginPath();
      ctx.arc(xPos(Number(x)),yPos(Number(y)),view.type==="scatter"?3:2,0,Math.PI*2);
      ctx.fill();
    }
  }
  return true;
}
