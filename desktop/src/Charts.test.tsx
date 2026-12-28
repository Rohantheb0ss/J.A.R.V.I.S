// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { chartData, csvText, dataRows, parseChart, rawCell, type View } from "./chartData";
import { ResponseMarkdown } from "./Markdown";
import { InteractiveChart, saveChart } from "./InteractiveChart";

const chart=chartData({type:"line",title:"Fixture",x:"Day",labels:["Mon","Tue","Wed","Thu"],
  series:[{name:"East",unit:"kW",values:[1,null,-2,3]},{name:"West",values:[11,12,13,14]}],
  partial:true,source:"Sensor"})!;
const view:View={type:"bar",hidden:[1],start:1,end:2};
let root:Root;
beforeEach(()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  root=createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(()=>{
  act(()=>root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();vi.unstubAllGlobals();
});

it("preserves decimal source values, dates, blanks and quoted Unicode while protecting text and headers",()=>{
  const c=parseChart('{"type":"line","title":"Test","x":"@title","labels":["2026-01-01T09:00:00+04:00","A,\\\"B\\\"\\n\u03a9","  =2+3","\\t+bad","-cmd"],"series":[{"name":"=SUM(A1)","unit":"m","values":[-1.234567890123456789,null,0,3,-5]}]}')!;
  expect(csvText(c)).toBe(`\ufeff"'@title","'=SUM(A1) (m)"\r\n"2026-01-01T09:00:00+04:00",-1.234567890123456789\r\n"A,""B""\r\n\u03a9",\r\n"'  =2+3",0\r\n"'\t+bad",3\r\n"'-cmd",-5\r\n`);
});
it("preserves separate scatter series, sample pairs, discontinuities and all raw rows",()=>{
  const raw={title:"Observed",type:"scatter",x:"Time (s)",y:"Speed",series:[
    {name:"Test",unit:"m/s",points:[[1,2],[2,null],[5,-3]]},{name:"Pair",points:[[7,3]]}]};
  expect(dataRows(chartData(raw)!).map(r=>r.map(rawCell))).toEqual([
    ["Series","Time (s)","Speed","Unit"],["Test","1","2","m/s"],["Test","2","","m/s"],
    ["Test","5","-3","m/s"],["Pair","7","3",""]]);
  const csv=csvText(chartData({...raw,type:"function"})!);
  expect(csv).toContain("calculated samples");
  expect(csv).toContain('"Test",2,,"m/s"');
  expect(csvText(chart)).toContain('"Thu",3,14');
});
it("rejects invalid shapes, unsafe numbers, huge arrays and expressions",()=>{
  for(const n of ["NaN","-1+cmd","1e999"," 1","=cmd",true,[],{}])
    expect(chartData({title:"x",type:"bar",labels:["A"],series:[{name:"A",values:[n]}]})).toBeNull();
  expect(chartData({type:"function",title:"test",series:[{name:"A",points:Array(2050).fill([0,1])}]})).toBeNull();
  expect(parseChart("{")).toBeNull();
});
it("offers charting after streaming only and leaves normal Markdown and invalid data alone",()=>{
  const text="| Day | Measure |\n|---|---|\n|Fri|0|\n|Sat|-1.23|";
  act(()=>root.render(<ResponseMarkdown text={text} draft/>));
  expect(document.querySelector(".data-chart")).toBeNull();
  act(()=>root.render(<ResponseMarkdown text={text}/>));
  expect(document.querySelector("table")).toBeTruthy();
  expect(document.querySelector(".data-chart button")?.textContent).toBe("Show chart");
  act(()=>root.render(<ResponseMarkdown text={text.replace("0","unknown")+"\n\n```chart\nbad\n```"}/>));
  expect(document.querySelector(".data-chart")).toBeNull();
  expect(document.querySelector("pre")?.textContent).toBe("bad");
});

function mockSurface(){
  const ctx={measureText:(t:string)=>({width:t.length*7}),scale:vi.fn(),fillRect:vi.fn(),fillText:vi.fn(),
    beginPath:vi.fn(),moveTo:vi.fn(),lineTo:vi.fn(),stroke:vi.fn(),fill:vi.fn(),arc:vi.fn(),fillStyle:""};
  vi.spyOn(HTMLCanvasElement.prototype,"getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  return ctx;
}

it("exports a detached themed PNG of just the selected view then releases the buffer",async()=>{
  const ctx=mockSurface();
  const node=document.createElement("div");
  node.style.setProperty("--accent","#ff9a00");
  node.style.setProperty("--panel","#112233");
  document.body.append(node);
  vi.spyOn(node,"getBoundingClientRect").mockReturnValue({width:400} as DOMRect);
  let surface:HTMLCanvasElement|undefined;
  vi.spyOn(HTMLCanvasElement.prototype,"toBlob").mockImplementation(function(this:HTMLCanvasElement,cb) {
    surface=this;
    expect(this.width).toBe(800);
    expect(this.width*this.height).toBeLessThanOrEqual(6000000);
    cb(new Blob(["PNG"]));
  });
  const writer={write:vi.fn(),close:vi.fn(),abort:vi.fn()};
  vi.stubGlobal("showSaveFilePicker",async()=>({name:"test.png",createWritable:async()=>writer}));
  expect(await saveChart("png",chart,view,node,new AbortController().signal)).toBe("PNG saved.");
  expect(surface?.width).toBe(0);
  expect(surface?.height).toBe(0);
  expect(ctx.fillStyle).toBe("#ff9a00");
  expect(ctx.fillRect).toHaveBeenCalledTimes(3); // Background, legend swatch, one bar. Tue is missing.
  const labels=ctx.fillText.mock.calls.map(([s])=>s);
  expect(labels).toEqual(expect.arrayContaining(["Fixture","Tue","Wed","East (kW)","Source: Sensor","Partial coverage"]));
  for(const absent of ["Mon","Thu","West"]) expect(labels).not.toContain(absent);
  expect(writer.close).toHaveBeenCalledOnce();
});
it("reports missing support, cancellation, bad extensions, failed writes and unmount without success",async()=>{
  const stop=new AbortController();
  const run=()=>saveChart("csv",chart,view,document.body,stop.signal);
  expect(await run()).toMatch(/unavailable/);
  const picker=vi.fn().mockRejectedValueOnce(new DOMException("cancelled","AbortError"));
  vi.stubGlobal("showSaveFilePicker",picker);
  expect(await run()).toMatch(/cancelled/);
  const writer={write:vi.fn().mockRejectedValueOnce(Error("redacted")),abort:vi.fn().mockResolvedValue(undefined),close:vi.fn()};
  const file={name:"bad.exe",createWritable:vi.fn(async()=>writer)};
  picker.mockResolvedValue(file);
  expect(await run()).toMatch(/ending/);
  expect(file.createWritable).not.toHaveBeenCalled();
  file.name="data.csv";
  expect(await run()).toMatch(/Could not save/);
  expect(writer.abort).toHaveBeenCalledOnce();
  expect(writer.close).not.toHaveBeenCalled();
  writer.close.mockRejectedValueOnce(Error("failed commit"));
  expect(await run()).toMatch(/Could not save/);
  expect(await run()).toBe("CSV saved.");
  const pending=run();
  stop.abort();
  expect(await pending).toMatch(/cancelled/);
  expect(file.createWritable).toHaveBeenCalledTimes(3);
});

it("keeps all series for CSV after zoom and aborts an in-flight save on unmount",async()=>{
  mockSurface();
  let finish!:()=>void;
  const writer={
    write:vi.fn((_blob:Blob)=>new Promise<void>(resolve=>{finish=resolve;})),
    close:vi.fn(),abort:vi.fn(async()=>{}),
  };
  vi.stubGlobal("showSaveFilePicker",async()=>({name:"all.csv",createWritable:async()=>writer}));
  act(()=>root.render(<InteractiveChart chart={chart}/>));
  const click=(selector:string)=>act(()=>{document.querySelector<HTMLButtonElement>(selector)!.click();});
  click(".chart-key button:last-child");
  click('[aria-label="Zoom in"]');
  click("[aria-expanded]");
  await act(async()=>{document.querySelector<HTMLButtonElement>(".chart-choices button:last-child")!.click();});
  const body=await new Promise((resolve,reject)=>{
    const reader=new FileReader();
    reader.onload=()=>resolve(reader.result);
    reader.onerror=()=>reject(reader.error);
    reader.readAsText(writer.write.mock.calls[0][0]);
  });
  expect(body).toBe(csvText(chart).slice(1)); // FileReader consumes the UTF-8 BOM.
  act(()=>root.render(null));
  await act(async()=>finish());
  expect(writer.abort).toHaveBeenCalledOnce();
  expect(writer.close).not.toHaveBeenCalled();
});
