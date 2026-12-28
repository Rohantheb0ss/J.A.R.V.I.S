// @vitest-environment jsdom
import {act} from "react";
import {createRoot, type Root} from "react-dom/client";
import {afterEach,beforeEach,expect,it,vi} from "vitest";
import {InkWindow} from "./Ink";
import {Guide,Pointer} from "./Guide";

const mock=vi.hoisted(()=>({invoke:vi.fn(),listener:()=>{}}));
vi.mock("@tauri-apps/api/core",()=>({invoke:mock.invoke}));
vi.mock("@tauri-apps/api/event",()=>({listen:async (_:string,f:()=>void)=>{mock.listener=f;return ()=>{};}}));
vi.mock("./GlassOrb",()=>({GlassOrb:()=>null}));
let root:Root;
const mark={kind:"arrow",xy:[10,30,72,90],ink:"mint",text:""};
beforeEach(()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  vi.stubGlobal("matchMedia",()=>({matches:false}));
  mock.invoke.mockReset().mockImplementation(async (name,args)=>{
    if(name==="ink_external")return true;
    if(name==="ink_board")return args.mode==="dock"?[-1600,0]:[0,0];
    if(name==="pointer_ink")return [mark];
    if(name==="guide_request")return {message:"Local crop",preview:"data:image/png;base64,AA==",watching:false};
  });
  document.body.innerHTML="<div id='test'></div>";
  root=createRoot(document.getElementById("test")!);
});
afterEach(()=>{act(()=>root.unmount());vi.useRealTimers();vi.unstubAllGlobals();});
it("keeps manual tools contextual and shares the selected appearance with the guide",async()=>{
  localStorage.setItem("display.liquid-glass", '{"theme":1,"reduced":true}');
  await act(async()=>root.render(<InkWindow/>));
  const tools=()=>document.querySelector('[aria-label="Pen"]');
  expect(tools()).toBeNull();
  expect(document.querySelector(".ink-board")?.getAttribute("data-theme")).toBe("1");
  await act(async()=>button("Draw").click());
  expect(tools()).toBeTruthy();
  await act(async()=>button("Select").click());
  expect(tools()).toBeNull();
  expect(button("Rectangle")).toBeTruthy();
  await act(async()=>button("Guide this app").click());
  expect(document.querySelector(".live-guide")?.getAttribute("data-theme")).toBe("1");
  expect(document.querySelector(".live-guide")?.getAttribute("data-reduced")).toBe("true");
  localStorage.removeItem("display.liquid-glass");
});

it("carries Quick Ask into read-only guidance and never submits a proposal without a local handoff",async()=>{
  const question="Show me how to calculate 172 times 48.";
  mock.invoke.mockImplementation(async (name,args)=>{
    if(name==="ink_external")return true;
    if(name==="ink_board")return [0,0];
    if(name==="guide_intro")return {question,review:false};
    if(name==="guide_request")return {message:"Use the keys",control:true,watching:args.command.action==="ask"};
    if(name==="propose_control")return {message:"Verified display change after 7 invocation(s). Display is 8,256.",finished:true};
  });
  await act(async()=>root.render(<InkWindow/>));
  expect(mock.invoke.mock.calls.filter(([name])=>name==="guide_request").map(([,args])=>args.command)).toEqual([
    {action:"inspect",area:null},{action:"ask",text:question,image:false}
  ]);
  expect(mock.invoke.mock.calls.some(([name])=>name==="propose_control")).toBe(false);
  await act(async()=>button("Review action").click());
  expect(mock.invoke).toHaveBeenCalledWith("propose_control",{text:""});
  expect(mock.invoke.mock.calls.some(([name])=>name==="guide_decide")).toBe(false);
  expect(document.body.textContent).toContain("8,256");
  expect(button("Review action").disabled).toBe(true);
});
it("keeps the model's action suggestion as a draft and keeps controls out of crop questions",async()=>{
  mock.invoke.mockImplementation(async name=>{
    if(name==="ink_external")return true;
    if(name==="ink_board")return [0,0];
    if(name==="guide_intro")return {question:"Choose Clear",review:true};
    if(name==="guide_request")return {message:"Approved inspection",control:true};
  });
  await act(async()=>root.render(<InkWindow/>));
  expect(document.querySelector("input")?.value).toBe("Choose Clear");
  expect(mock.invoke.mock.calls.some(([name])=>name==="propose_control")).toBe(false);
  await act(async()=>root.render(<Guide selection={{mode:"crop",a:[1,2],b:[30,40],scale:1}} close={()=>{}}/>));
  expect(document.querySelector('[aria-label="Review action"]')).toBeNull();
});

it("silences playback and keeps action review unavailable while dictating",async()=>{
  const speak=vi.fn();
  vi.stubGlobal("speechSynthesis",{cancel:vi.fn(),speak,getVoices:()=>[{localService:true,lang:"en"}]});
  vi.stubGlobal("SpeechSynthesisUtterance",class {});
  mock.invoke.mockImplementation(async name=>{
    if(name==="ink_board")return [0,0];
    if(name==="guide_request")return {message:"Ready",control:true,watching:true};
    if(name==="dictate")return new Promise(()=>{});
  });
  await act(async()=>root.render(<Guide selection={{mode:"inspect",scale:1}} close={()=>{}}/>));
  await act(async()=>button("Repeat").click());
  expect(speak).toHaveBeenCalledTimes(1);
  await act(async()=>document.querySelector<HTMLButtonElement>('[aria-label="Dictate with Gemini Live"]')!.click());
  expect(button("Repeat").disabled).toBe(true);
  expect(button("Resume").disabled).toBe(true);
  expect(button("Review action").disabled).toBe(true);
  await act(async()=>button("Repeat").click());
  expect(speak).toHaveBeenCalledTimes(1);
});

it("preserves an interruption warning when the guide closes after action approval",async()=>{
  mock.invoke.mockImplementation(async name=>{
    if(name==="ink_board")return [0,0];
    if(name==="guide_request")return {message:"Ready",control:true,watching:false};
    if(name==="propose_control")return new Promise(()=>{});
  });
  await act(async()=>root.render(<Guide selection={{mode:"inspect",scale:1,intro:{question:"Choose Clear",review:true}}} close={()=>{}}/>));
  await act(async()=>button("Review action").click());
  const notice=mock.listener as (event:unknown)=>void;
  await act(async()=>notice({payload:{kind:"guide_approval",id:"a",preview:"Clear"}}));
  await act(async()=>button("Approve").click());
  await act(async()=>notice({payload:{kind:"guide_ended"}}));
  expect(document.body.textContent).toContain("may have occurred");
});

it("shows the action first and keeps the verification message separate",async()=>{
  mock.invoke.mockImplementation(async name=>name==="ink_board"?[0,0]:{
    message:"1 / 7 · Waiting for the expected change",step:"Choose 1",watching:true
  });
  await act(async()=>root.render(<Guide selection={{mode:"inspect",scale:1}} close={()=>{}}/>));
  expect(document.querySelector(".live-guide h2")?.textContent).toBe("Choose 1");
  expect(document.querySelector(".live-guide [role=status]")?.textContent).toContain("Waiting for the expected change");
  expect(document.querySelector(".guide-content .guide-actions")).toBeNull();
  expect(document.querySelector(".guide-controls .guide-actions")).toBeTruthy();
});

it("opens Guide this app before drawing and asks about controls without requesting an image",async()=>{
  mock.invoke.mockImplementation(async name=>{
    if(name==="ink_external")return true;
    if(name==="ink_board")return [0,0];
    if(name==="guide_request")return {message:"Controls available",watching:false};
  });
  await act(async()=>root.render(<InkWindow/>));
  const button=Array.from(document.querySelectorAll("button")).find(b=>b.textContent==="Guide this app")!;
  await act(async()=>button.click());
  expect(document.querySelector("img")).toBeNull();
  const input=document.querySelector<HTMLInputElement>('[aria-label="Ask about this app"]')!;
  const text="Where is Clear?";
  await act(async()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(input,text);
    input.dispatchEvent(new Event("input",{bubbles:true}));
  });
  await act(async()=>document.querySelector<HTMLButtonElement>('[aria-label="Ask ChatGPT"]')!.click());
  const calls=mock.invoke.mock.calls.filter(([cmd])=>cmd==="guide_request").map(([,args])=>args.command);
  expect(calls).toEqual([{action:"inspect",area:null},{action:"ask",image:false,text}]);
});
it("captures the full freehand loop once even when it ends where it began, then waits for approval",async()=>{
  await act(async()=>root.render(<InkWindow/>));
  const pad=document.querySelector(".ink-board>svg")!;
  Object.assign(pad,{setPointerCapture:()=>{}});
  for(const [type,x,y] of [["pointerdown",200,100],["pointermove",300,200],["pointermove",200,250],["pointermove",100,200],["pointerup",200,100]] as const){
    await act(async()=>{pad.dispatchEvent(Object.assign(new MouseEvent(type,{clientX:x,clientY:y,bubbles:true}),{pointerId:1}));});
  }
  expect(mock.invoke).toHaveBeenCalledWith("ink_board",{mode:"dock",selection:[100,100,200,150]});
  const calls=mock.invoke.mock.calls.filter(([cmd])=>cmd==="guide_request");
  expect(calls).toEqual([["guide_request",{command:{action:"crop",area:[-1500,100,200,150]}}]]);
  expect(document.querySelector("img")?.alt).toBe("Local crop for review");
  expect(document.body.textContent).toContain("Send & draw");
});
it("keeps the exact crop after docking and refuses capture when no panel position fits",async()=>{
  const selection={mode:"crop" as const,scale:1.25,a:[292,121.6] as [number,number],b:[800.8,439.2] as [number,number]};
  vi.stubGlobal("devicePixelRatio",1.25);
  mock.invoke.mockImplementation(async(name,args)=>{
    if(name==="ink_board"&&args.mode==="dock")throw "No room for the guide";
  });
  await act(async()=>root.render(<Guide selection={selection} close={()=>{}}/>));
  expect(mock.invoke).toHaveBeenCalledWith("ink_board",{mode:"dock",selection:[365,152,636,397]});
  expect(mock.invoke.mock.calls.some(([cmd])=>cmd==="guide_request")).toBe(false);
  expect(document.body.textContent).toContain("No room for the guide");
  expect(document.querySelector("img,form")).toBeNull();
});

it("drags from the title and grip without docking, closing or changing the crop",async()=>{
  const close=vi.fn();
  await act(async()=>root.render(<Guide selection={{mode:"crop",scale:1,a:[40,40],b:[200,200]}} close={close}/>));
  mock.invoke.mockClear();
  const press=(selector:string,button=0)=>document.querySelector(selector)!.dispatchEvent(
    new MouseEvent("mousedown",{button,bubbles:true,cancelable:true}));
  await act(async()=>{
    press("header b");
    press("header");
    press('[aria-label="Drag guide"] svg');
    press("header b",2);
    press('[aria-label="Switch side"] svg');
    press('[aria-label="Close guide"] svg');
    press("section");
  });
  expect(mock.invoke.mock.calls).toEqual(Array(3).fill(["ink_board",{mode:"drag",selection:null}]));
  expect(close).not.toHaveBeenCalled();
  expect(document.querySelector("img")?.alt).toBe("Local crop for review");
  await act(async()=>document.querySelector<HTMLButtonElement>('[aria-label="Switch side"]')!.click());
  expect(mock.invoke).toHaveBeenLastCalledWith("ink_board",{mode:"move",selection:null});
  await act(async()=>document.querySelector<HTMLButtonElement>('[aria-label="Close guide"]')!.click());
  expect(close).toHaveBeenCalledTimes(1);
});

it("denying transmission discards the preview and prevents a labels-only fallback",async()=>{
  await act(async()=>root.render(<Guide selection={{mode:"crop",scale:1,a:[40,40],b:[200,200]}} close={()=>{}}/>));
  mock.invoke.mockRejectedValueOnce("Transmission denied.");
  await act(async()=>{document.querySelector("form")!.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));});
  expect(document.body.textContent).toContain("Transmission denied");
  expect(document.querySelector("img,form")).toBeNull();
  const cmds=mock.invoke.mock.calls.filter(([cmd])=>cmd==="guide_request").map(([,args])=>args.command);
  expect(cmds).toEqual([{action:"crop",area:[-1560,40,160,160]},{action:"ask",image:true,text:"Explain this step by step."}]);
});

const proof=[
  {page:[0,2],step:"Use the conjugate",equation:"csc θ − cot θ = 1/p",message:"The two factors multiply to one."},
  {page:[1,2],step:"Divide the difference by the sum",equation:"cos θ = {p^2 − 1}/{p^2 + 1}",message:"The factor of two cancels."},
].map(item=>({...item,watching:true,preview:null}));
async function showProof(){
  vi.useFakeTimers();
  await act(async()=>root.render(<Guide selection={{mode:"crop",scale:1,a:[40,40],b:[240,160]}} close={()=>{}}/>));
  mock.invoke.mockImplementation(async(name,args)=>name==="guide_request"?proof[args.command.index??0]:undefined);
  await act(async()=>{document.querySelector("form")!.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));});
}
const button=(name:string)=>Array.from(document.querySelectorAll("button")).find(b=>b.textContent===name)!;
it("shows the worked line first, reveals why, and waits for Next even through repeated checks",async()=>{
  await showProof();
  expect(document.body.textContent).toContain(proof[0].step);
  expect(document.querySelector(".fraction")?.textContent).toBe("1p");
  expect(document.body.textContent).not.toContain(proof[0].message);
  await act(async()=>vi.advanceTimersByTimeAsync(2500));
  expect(document.body.textContent).toContain(proof[0].message);
  await act(async()=>vi.advanceTimersByTimeAsync(18000));
  expect(mock.invoke.mock.calls.some(([,args])=>args?.command?.action==="slide")).toBe(false);
  await act(async()=>button("Next").click());
  expect(document.body.textContent).toContain(proof[1].step);
  expect(document.querySelectorAll(".fraction sup")).toHaveLength(2);
  expect(document.body.textContent).not.toContain(proof[0].message);
  expect(document.body.textContent).not.toContain(proof[1].message);
  await act(async()=>vi.advanceTimersByTimeAsync(2500));
  expect(document.body.textContent).toContain(proof[1].message);
  await act(async()=>button("Replay").click());
  expect(document.body.textContent).toContain(proof[0].step);
});

it("shows the reason immediately with reduced motion and advances only when Play is selected",async()=>{
  vi.stubGlobal("matchMedia",()=>({matches:true}));
  await showProof();
  expect(document.body.textContent).toContain(proof[0].message);
  await act(async()=>button("Play").click());
  await act(async()=>vi.advanceTimersByTimeAsync(8000));
  expect(document.body.textContent).toContain(proof[1].step);
  expect(document.body.textContent).toContain(proof[1].message);
});

it.each([true,false])("keeps Next stable during a pending check and advances once only if valid (%s)",async(valid)=>{
  await showProof();
  const next=button("Next");
  let finish!:()=>void;
  mock.invoke.mockImplementationOnce(()=>new Promise((resolve,reject)=>{
    finish=()=>valid?resolve(proof[0]):reject("The window changed.");
  }));
  await act(async()=>vi.advanceTimersByTimeAsync(650));
  expect(mock.invoke).toHaveBeenLastCalledWith("guide_request",{command:{action:"tick"}});
  expect(next.disabled).toBe(false);
  await act(async()=>{next.click();next.click();});
  const slides=()=>mock.invoke.mock.calls.filter(([,args])=>args?.command?.action==="slide");
  expect(slides()).toHaveLength(0);
  await act(async()=>finish());
  expect(slides()).toHaveLength(valid?1:0);
  expect(document.body.textContent).toContain(valid?proof[1].step:"The window changed.");
});

it("renders only the current strokes in the noninteractive marker and drops them when cleared",async()=>{
  await act(async()=>root.render(<Pointer/>));
  expect(document.querySelector(".pen-line")?.getAttribute("d")).toContain("M10 30");
  expect(document.querySelector(".sketch")?.getAttribute("preserveAspectRatio")).toBe("none");
  expect(document.querySelector("button")).toBeNull();
  mock.invoke.mockResolvedValue([]);
  await act(async()=>{mock.listener()});
  expect(document.querySelector(".pen-line")).toBeNull();
});


it("finds a control and compares inspections without model or action requests",async()=>{
  mock.invoke.mockImplementation(async (name,args)=>{
    if(name==="ink_board")return [0,0];
    if(name==="guide_request")return {message:args.command.action,watching:false,control:true};
  });
  await act(async()=>root.render(<Guide selection={{mode:"inspect",scale:window.devicePixelRatio}} close={()=>{}}/>));
  await act(async()=>button("What changed?").click());
  await act(async()=>button("Find a control").click());
  const input=document.querySelector<HTMLInputElement>('[aria-label="Exact control label"]')!;
  await act(async()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(input,"Clear");
    input.dispatchEvent(new Event("input",{bubbles:true}));
  });
  await act(async()=>button("Find").click());
  const commands=mock.invoke.mock.calls.filter(([name])=>name==="guide_request").map(([,arg])=>arg.command);
  expect(commands).toEqual([{action:"inspect",area:null},{action:"changes"},{action:"locate",label:"Clear"}]);
  expect(mock.invoke.mock.calls.some(([name])=>name==="propose_control")).toBe(false);
});

it("requires a fresh local review for every remaining guide operation",async()=>{
  mock.invoke.mockImplementation(async (name,args)=>{
    if(name==="ink_external")return true;
    if(name==="ink_board")return [0,0];
    if(name==="guide_intro")return {question:"Expand the menu then choose an item.",review:false};
    if(name==="guide_request")return {message:"Find the menu",control:true,watching:args.command.action==="ask"};
    if(name==="propose_control")return {message:"Partial workflow. Verified expand.",pending:["select"],finished:false};
  });
  await act(async()=>root.render(<InkWindow/>));
  await act(async()=>button("Review action").click());
  expect(mock.invoke.mock.calls.filter(([name])=>name==="propose_control")).toHaveLength(1);
  expect(button("Review next action").disabled).toBe(false);
  await act(async()=>button("Review next action").click());
  expect(mock.invoke.mock.calls.filter(([name])=>name==="propose_control")).toHaveLength(2);
  expect(mock.invoke.mock.calls.some(([name])=>name==="guide_decide")).toBe(false);
});

it("replaces a pointer on the native change signal and never treats a finished animation as a command",async()=>{
  mock.invoke.mockResolvedValue([]);
  await act(async()=>root.render(<Pointer/>));
  const first=document.querySelector(".live-pointer")!;
  expect(first.querySelector("svg path")).toBeTruthy();
  act(()=>{first.dispatchEvent(new Event("animationend",{bubbles:true}));});
  expect(mock.invoke.mock.calls).toEqual([["pointer_ink"]]);
  await act(async()=>mock.listener());
  const next=document.querySelector(".live-pointer")!;
  expect(next).not.toBe(first);
  expect(next.getAttribute("aria-hidden")).toBe("true");
  expect(next.getAttribute("data-reduced")).toBe("false");
});

it("pauses the marker while hidden and drops an outdated stroke response",async()=>{
  const hidden=vi.spyOn(document,"hidden","get").mockReturnValue(true);
  try {
    await act(async()=>root.render(<Pointer/>));
    expect(document.querySelector(".sketch")?.getAttribute("data-paused")).toBe("true");
    hidden.mockReturnValue(false);
    act(()=>{document.dispatchEvent(new Event("visibilitychange"));});
    expect(document.querySelector(".sketch")?.getAttribute("data-paused")).toBe("false");
    let finish!:()=>void;
    mock.invoke.mockImplementationOnce(()=>new Promise(resolve=>{finish=()=>resolve([mark]);}));
    act(()=>{mock.listener();});
    mock.invoke.mockResolvedValueOnce([]);
    await act(async()=>mock.listener());
    await act(async()=>finish());
    expect(document.querySelector(".pen-line")).toBeNull();
  } finally {hidden.mockRestore();}
});

it("ignores a duplicate local review notice after the first decision",async()=>{
  await act(async()=>root.render(<Guide selection={{mode:"crop",scale:1}} close={()=>{}}/>));
  const notice=mock.listener as (event:unknown)=>void;
  const payload={kind:"guide_approval",id:"first",preview:"Review crop"};
  await act(async()=>notice({payload}));
  const deny=button("Deny");
  expect(document.activeElement).toBe(deny);
  await act(async()=>{deny.click();deny.click();});
  await act(async()=>notice({payload}));
  expect(button("Approve")).toBeUndefined();
  expect(mock.invoke.mock.calls.filter(([cmd])=>cmd==="guide_decide")).toEqual([["guide_decide",{id:"first",allow:false}]]);
  await act(async()=>notice({payload:{...payload,id:"next"}}));
  expect(button("Deny")).toBeTruthy();
});

it("acknowledges a manual selection only after release without requesting a capture",async()=>{
  await act(async()=>root.render(<InkWindow/>));
  await act(async()=>button("Select").click());
  const pad=document.querySelector(".ink-board>svg")!;
  Object.assign(pad,{setPointerCapture:()=>{}});
  const drag=(type:string,x:number)=>act(()=>{
    pad.dispatchEvent(Object.assign(new MouseEvent(type,{clientX:x,clientY:x,bubbles:true}),{pointerId:1}));
  });
  drag("pointerdown",10);
  drag("pointermove",120);
  expect(document.querySelector(".guide-selection")?.getAttribute("data-selected")).not.toBe("true");
  drag("pointerup",120);
  expect(document.querySelector(".guide-selection")?.getAttribute("data-selected")).toBe("true");
  expect(button("Preview crop")).toBeTruthy();
  expect(mock.invoke.mock.calls.some(([name])=>name==="guide_request")).toBe(false);
});
