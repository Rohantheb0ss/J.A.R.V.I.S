import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Download, ChevronLeft, ChevronRight, Minus, Plus, RotateCcw, ChartColumn } from "lucide-react";
import { csvText, dataRows, domain, rawCell, seriesTitle, type Chart, type View } from "./chartData";
import { colors, paint } from "./paintChart";
import "./Charts.css";

type Format="png"|"csv";
type Picker = (options: {suggestedName:string; types:{description:string;accept:Record<string,string[]>}[];
  excludeAcceptAllOption:boolean})=>Promise<FileSystemFileHandle>;

async function pngFile(chart:Chart,view:View,node:HTMLElement,signal:AbortSignal) {
  const image=document.createElement("canvas");
  const clear=()=>{image.width=image.height=0;};
  signal.addEventListener("abort",clear,{once:true});
  try {
    if(!paint(image,chart,view,colors(node),node.getBoundingClientRect().width,true))
      throw Error("Unavailable");
    const blob=await new Promise<Blob|null>(done=>image.toBlob(done,"image/png"));
    if(!blob?.size) throw Error("Encoding failed");
    return blob;
  } finally {
    signal.removeEventListener("abort",clear);
    clear();
  }
}

// Save As is invoked directly from the click, before awaiting any work. No
// download fallback: automatic downloads cannot guarantee a chosen destination.
export async function saveChart(format:Format, chart:Chart, view:View, node:HTMLElement, signal:AbortSignal) {
  const host=window as Window & {showSaveFilePicker?:Picker};
  if (!host.showSaveFilePicker) return "Save As is unavailable in this window.";
  const mime=format==="png"?"image/png":"text/csv";
  const ext="."+format;
  let writer:FileSystemWritableFileStream|undefined;
  try {
    const file=await host.showSaveFilePicker({suggestedName:"jarvis-chart"+ext,excludeAcceptAllOption:true,
      types:[{description:format==="png"?"PNG chart":"CSV data",accept:{[mime]:[ext]}}]});
    signal.throwIfAborted();
    if(!file.name.toLowerCase().endsWith(ext)) return "Choose a file ending in "+ext+".";
    const blob=format==="csv"?new Blob([csvText(chart)],{type:"text/csv;charset=utf-8"}):
      await pngFile(chart,view,node,signal);
    signal.throwIfAborted();
    writer=await file.createWritable();
    signal.throwIfAborted();
    await writer.write(blob);
    signal.throwIfAborted();
    await writer.close();
    return format==="csv"?"CSV saved.":"PNG saved.";
  } catch (error) {
    if(writer) await writer.abort().catch(()=>{});
    return signal.aborted || error instanceof DOMException && error.name==="AbortError" ?
      "Save cancelled." : "Could not save. Check the destination and try again.";
  }
}

function DataTable({chart}:{chart:Chart}) {
  const [head,...rows]=dataRows(chart);
  return <div className="table-scroll" tabIndex={0}><table aria-label="Full chart data">
    <thead><tr>{head.map((cell,i)=><th key={i}>{rawCell(cell)}</th>)}</tr></thead>
    <tbody>{rows.map((row,i)=><tr key={i}>{row.map((v,j)=><td key={j}>{rawCell(v)}</td>)}</tr>)}</tbody>
  </table></div>;
}

export function InteractiveChart({chart,table}:{chart:Chart;table?:React.ReactNode}) {
  const extent=domain(chart).length;
  const [view,setView]=useState<View>({type:chart.type,hidden:[],start:0,end:extent-1});
  const [data,setData]=useState(!!table);
  const [open,setOpen]=useState(false);
  const [notice,setNotice]=useState("");
  const [saving,setSaving]=useState(false);
  const [unavailable,setUnavailable]=useState(false);
  const job=useRef<AbortController|null>(null);
  const surface=useRef<HTMLCanvasElement>(null);
  const menu=useRef<HTMLButtonElement>(null);
  const box=useRef<HTMLDivElement>(null);
  useEffect(()=>()=>job.current?.abort(),[]);
  useLayoutEffect(()=>{
    const canvas=surface.current;
    if(!canvas) return;
    const draw=()=>{
      const theme=colors(canvas);
      theme.inks.forEach((ink,i)=>box.current?.style.setProperty("--series-"+i,ink));
      setUnavailable(!paint(canvas,chart,view,theme,canvas.getBoundingClientRect().width));
    };
    draw();
    const resize=window.ResizeObserver && new ResizeObserver(draw);
    resize?.observe(canvas.parentElement!);
    const theme=canvas.closest("[data-theme]") ?? canvas.closest("main");
    const observer=new MutationObserver(draw);
    if(theme) observer.observe(theme,{attributes:true,attributeFilter:["data-theme","class"]});
    return ()=>{resize?.disconnect();observer.disconnect();canvas.width=canvas.height=0;};
  },[chart,view,data]);

  async function save(format:Format) {
    if(job.current || !surface.current) return;
    const controller=new AbortController();
    job.current=controller;
    setSaving(true);setNotice("");
    const result=await saveChart(format,chart,view,surface.current,controller.signal);
    if(controller.signal.aborted) return;
    job.current=null;
    setOpen(false);setSaving(false);setNotice(result);
    menu.current?.focus({preventScroll:true});
  }
  const size=view.end-view.start+1;
  function range(start:number,n:number) {
    const from=Math.min(extent-n,Math.max(0,Math.round(start)));
    setView({...view,start:from,end:from+n-1});
  }
  function zoom(n:number) {range(view.start+(size-n)/2,n);}
  const hidden=view.hidden;
  return <div className="data-chart" ref={box} onKeyDown={e=>{
    if(open && e.key==="Escape") {
      e.stopPropagation(); e.preventDefault(); setOpen(false);menu.current?.focus();
    }
  }}>
    {data && table?table:null}
    <div className="chart-tools">
      {!data && <strong>{chart.title}</strong>}
      <button type="button" disabled={saving} onClick={()=>{setOpen(false);setData(!data);setNotice("");}}>
        {data?<><ChartColumn/>Show chart</>:"View data"}</button>
      {!data && <button ref={menu} type="button" aria-expanded={open} aria-disabled={saving}
        onClick={()=>{if(!saving){setOpen(!open);setNotice("");}}}><Download/>Export</button>}
    </div>
    {data?!table && <DataTable chart={chart}/>:<>
      {open && <div className="chart-choices" role="group" aria-label="Export chart">
        <button type="button" disabled={saving || unavailable} onClick={()=>void save("png")}>Save chart as PNG<small>Current view</small></button>
        <button type="button" disabled={saving} onClick={()=>void save("csv")}>Save data as CSV<small>All rows and series, including hidden data</small></button>
      </div>}
      {(saving || notice) && <div role="status">{saving?"Saving\u2026":notice}</div>}
      <div className="chart-tools">
        {chart.labels && <select disabled={saving} aria-label="Chart type" value={view.type}
          onChange={e=>setView({...view,type:e.target.value as "line"|"bar"})}>
          <option value="bar">Bar</option><option value="line">Line</option></select>}
        <button type="button" aria-label="Previous range" disabled={saving || !view.start} onClick={()=>range(view.start-size/2,size)}><ChevronLeft/></button>
        <button type="button" aria-label="Zoom out" disabled={saving || size===extent} onClick={()=>zoom(Math.min(extent,size*2))}><Minus/></button>
        <button type="button" aria-label="Zoom in" disabled={saving || size<=2} onClick={()=>zoom(Math.ceil(size/2))}><Plus/></button>
        <button type="button" aria-label="Next range" disabled={saving || view.end===extent-1} onClick={()=>range(view.start+size/2,size)}><ChevronRight/></button>
        <button type="button" aria-label="Reset zoom" disabled={saving || size===extent} onClick={()=>range(0,extent)}><RotateCcw/></button>
      </div>
      <div className="chart-tools chart-key">
        {chart.series.map((s,i)=><button type="button" key={i} aria-pressed={!hidden.includes(i)}
          disabled={saving || (hidden.length===chart.series.length-1 && !hidden.includes(i))}
          onClick={()=>setView({...view,hidden:hidden.includes(i)?hidden.filter(n=>n!==i):[...hidden,i]})}>
          <i style={{background:"var(--series-"+i+")"}}/>{seriesTitle(s)}</button>)}
      </div>
      <div><canvas ref={surface} role="img" aria-label={chart.title+", "+view.type+" chart. See View data for full values."}/></div>
      {unavailable && <span role="status">Drawing unavailable. View data or export CSV.</span>}
      {chart.notes.map((note,i)=><div className="chart-note" key={i}>{note}</div>)}
    </>}
  </div>;
}
