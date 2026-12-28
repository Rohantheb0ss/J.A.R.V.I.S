// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Pilot } from "./Pilot";

const bridge = vi.hoisted(() => ({
  route: vi.fn(),
  invoke: vi.fn(),
  hooks: new Map<string,(event:{payload:unknown})=>void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({invoke:(name:string,args?:{command?:{action:string}})=>
  name==="pilot_request" && args?.command?.action==="route" ? bridge.route(args) : bridge.invoke(name,args)}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name:string, fn:(event:{payload:unknown})=>void) => {
    bridge.hooks.set(name,fn);
    return () => bridge.hooks.delete(name);
  },
}));

let root: Root, id: string, transcript:(text:string)=>void, result:(value:unknown)=>void;
const history = {revision:1, act:true, objective:"Calculate", latest:"Multiply", verified:["Pressed 7"],
  pending:["Multiply"], uncertain:false, incomplete:0, observed:0, finished:false, budget:6};
const info = {epoch:5,target:"Calculator", inspection:true, control:true, shortcut:"Ctrl+Alt+P", emergency:"Ctrl+Alt+Shift+P", history:null};
const field = () => document.querySelector<HTMLInputElement>('[aria-label="Pilot prompt"]')!;
const button = (name:string) => [...document.querySelectorAll("button")].find(b => b.ariaLabel===name || b.textContent===name);
const clicked = async(name:string) => { await act(async()=>button(name)!.click()); };
const emit = async(payload:unknown, name="guide-status") => { await act(async()=>bridge.hooks.get(name)?.({payload})); };
const gestures = async (kind:string, delay=0) => {
  await act(async()=>{
    button("Focus prompt")!.dispatchEvent(Object.assign(new MouseEvent(kind,{bubbles:true}),{pointerId:7,isPrimary:true}));
    vi.advanceTimersByTime(delay);
  });
};
const calls = (cmd:string) => bridge.invoke.mock.calls.filter(([name])=>name===cmd);
function type(text:string){
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field(),text);
    field().dispatchEvent(new Event("input",{bubbles:true}));
  });
}
beforeEach(async()=>{
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  vi.stubGlobal("matchMedia",()=>({matches:true, addEventListener(){}, removeEventListener(){}}));
  vi.spyOn(HTMLCanvasElement.prototype,"getContext").mockReturnValue(null);
  bridge.route.mockReset().mockResolvedValue({route:"guide"});
  bridge.invoke.mockReset().mockImplementation(async(cmd,args)=>{
    if(cmd==="pilot_info")return info;
    if(cmd==="pilot_request")return new Promise(resolve=>{result=resolve;});
    if(cmd==="dictate"){id=args.id;return new Promise<string>(resolve=>{transcript=resolve;});}
  });
  root=createRoot(document.body.appendChild(document.createElement("div")));
  await act(async()=>root.render(<Pilot/>));
});
afterEach(async()=>{
  await act(async()=>root.unmount());
  expect(bridge.hooks.size).toBe(0);
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("opens on the prompt with the microphone off and makes no inspection on hover or short press",async()=>{
  expect(document.activeElement).toBe(field());
  expect(document.querySelector("main")?.dataset.reduced).toBe("true");
  expect(document.body.textContent).toContain("Calculator");
  await gestures("pointerover",900);
  await gestures("pointerdown",300);
  await gestures("pointerup",500);
  expect(bridge.invoke.mock.calls.map(([name])=>name)).toEqual(["pilot_info"]);
  await act(async()=>window.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape"})));
  expect(calls("pilot_close")).toHaveLength(1);
});

it.each(["pointerup","lostpointercapture","blur"])("cancels on %s before readiness and drops late transcripts",async(kind)=>{
  await gestures("pointerdown",500);
  if(kind==="blur")await act(async()=>window.dispatchEvent(new Event("blur")));
  else await gestures(kind);
  expect(bridge.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:false});
  await emit({id,state:"connecting"},"dictation-state");
  await act(async()=>transcript("yes"));
  expect(field().value).toBe("");
  expect(calls("dictation_ready")).toHaveLength(0);
  expect(calls("pilot_request")).toHaveLength(0);
});

it("combines spoken and typed text for local review, then submits only after explicit send",async()=>{
  type("Calculate");
  await gestures("pointerdown",500);
  await emit({id,state:"connecting"},"dictation-state");
  await emit({id,state:"listening",level:.25},"dictation-state");
  expect(button("Finish dictation")).toBeTruthy();
  await gestures("pointerup");
  await act(async()=>transcript("seven"));
  expect(field().value).toBe("Calculate seven");
  expect(calls("pilot_request")).toHaveLength(0);
  expect(calls("guide_decide")).toHaveLength(0);
  await clicked("Send to Pilot");
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:5,command:{action:"ask",text:"Calculate seven",act:false}});
});

it("withdraws stale approval on Stop and ignores its late result until a deliberate revised request",async()=>{
  bridge.route.mockResolvedValue({route:"act"});
  type("Calculate");
  await clicked("Send to Pilot");
  const late=result;
  await emit({kind:"guide_approval",id:"one",preview:"Press 7",action:true});
  expect(document.body.textContent).toContain("Press 7");
  expect(button("Dictate with Gemini Live")?.disabled??true).toBe(true);
  await clicked("Stop");
  expect(calls("pilot_stop").length).toBeGreaterThan(0);
  await emit({kind:"guide_approval",id:"one",preview:"Press 7",action:true});
  await act(async()=>late({finished:true,message:"Old result",pilot:{...history,pending:[]}}));
  expect(document.body.textContent).not.toContain("Press 7");
  expect(document.body.textContent).not.toContain("Old result");
  expect(calls("guide_decide")).toHaveLength(0);
  expect(calls("pilot_request")).toHaveLength(1);
  type("Use 8 instead");
  await clicked("Send to Pilot");
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:5,command:{action:"ask",text:"Use 8 instead",act:true}});
});

it("commits only the current exact approval on key release and never marks a partial result complete",async()=>{
  bridge.route.mockResolvedValue({route:"act"});
  type("Calculate");
  await clicked("Send to Pilot");
  await emit({kind:"guide_approval",id:"one",action:true,preview:"Press 7"});
  const approve=button("Approve once")!;
  act(()=>approve.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true})));
  expect(calls("guide_decide")).toHaveLength(0);
  await act(async()=>approve.dispatchEvent(new KeyboardEvent("keyup",{key:"Enter",bubbles:true})));
  expect(bridge.invoke).toHaveBeenCalledWith("guide_decide",{id:"one",allow:true});
  // A verified operation may itself be finished while other steps are pending.
  await act(async()=>result({message:"Checked 7",finished:true,pilot:history}));
  expect(document.querySelector(".pilot-verified")).toBeNull();
  await clicked("Show details");
  expect(document.body.textContent).toContain("Pressed 7");
  expect(document.body.textContent).toContain("Multiply");
  expect(calls("pilot_request")).toHaveLength(1);
  await clicked("Resume");
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:5,command:{action:"ask",text:"",act:true}});
});

it("only checks a running guide and stops checks and late replies on emergency pause",async()=>{
  type("Point out the key");
  await clicked("Send to Pilot");
  const current={...history,act:false,pending:[]};
  await act(async()=>result({message:"Waiting",step:"Press 7",watching:true,finished:false,pilot:current}));
  await act(async()=>vi.advanceTimersByTime(1300));
  expect(calls("pilot_request")).toHaveLength(2);
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:5,command:{action:"tick"}});
  const late=result;
  bridge.invoke.mockImplementation(async(cmd)=>cmd==="pilot_info"?{...info,history:current,epoch:6}:undefined);
  await emit({kind:"pilot_paused"});
  await act(async()=>late({message:"Late step",watching:true}));
  await act(async()=>vi.advanceTimersByTime(3000));
  expect(calls("pilot_request")).toHaveLength(2);
  expect(document.body.textContent).not.toContain("Late step");
  await clicked("Resume");
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:6,command:{action:"ask",act:false,text:""}});
});

it("keeps a spoken revision editable after a physical pause and waits for a deliberate request",async()=>{
  bridge.route.mockResolvedValue({route:"act"});
  type("Press seven");
  await clicked("Send to Pilot");
  const late=result;
  await emit({kind:"desktop_status",state:"paused",message:"Paused — you took control"});
  expect(document.body.textContent).toContain("you took control");
  await gestures("pointerdown",500);
  await emit({id,state:"connecting"},"dictation-state");
  await emit({id,state:"listening"},"dictation-state");
  await gestures("pointerup");
  await act(async()=>transcript("Use eight"));
  await act(async()=>late({message:"Old approval",finished:true,pilot:history}));
  expect(field().value).toBe("Use eight");
  expect(calls("pilot_request")).toHaveLength(1);
  expect(calls("guide_decide")).toHaveLength(0);
  await clicked("Send to Pilot");
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:5,command:{action:"ask",act:true,text:"Use eight"}});
});

it("points the glint only at a native marker during execution and retires it on the verified receipt",async()=>{
  await emit({kind:"pilot_direction",degrees:45});
  expect(document.querySelector(".pilot-glint")).toBeNull();
  bridge.route.mockResolvedValue({route:"act"});
  type("Press seven");
  await clicked("Send to Pilot");
  await emit({kind:"desktop_status",state:"executing",message:"Checking the resulting state."});
  expect(document.querySelector(".pilot-glint")).toBeNull();
  await emit({kind:"pilot_direction",degrees:-120});
  expect(document.querySelector<HTMLElement>(".pilot-glint")?.style.transform).toBe("rotate(-120deg)");
  await act(async()=>result({message:"Verified 7",finished:true,pilot:{...history,finished:true,pending:[]}}));
  expect(document.querySelector(".pilot-glint")).toBeNull();
  expect(document.querySelector(".pilot-verified")).toBeTruthy();
  expect(button("Resume")).toBeUndefined();
});

it.each([{uncertain:true},{incomplete:1}])("does not resume interrupted work %o or leak it into Guide after changing mode",async interrupted=>{
  bridge.route.mockResolvedValue({route:"act"});
  type("Calculate");
  await clicked("Send to Pilot");
  await act(async()=>result({message:"Effect unknown",finished:false,pilot:{...history,...interrupted}}));
  expect(button("Resume")?.disabled??true).toBe(true);
  bridge.route.mockResolvedValue({route:"guide"});
  expect(calls("pilot_request")).toHaveLength(1);
  type("Where is memory?");
  await clicked("Send to Pilot");
  expect(calls("pilot_stop").length).toBeGreaterThan(0);
  expect(bridge.invoke).toHaveBeenCalledWith("pilot_request",{epoch:5,command:{action:"ask",text:"Where is memory?",act:false}});
});

it("ignores old reviews and retirement after revision and reflects Stop remapping",async()=>{
  await emit({kind:"pilot_shortcut",binding:"Ctrl+Alt+J"});
  expect(button("Stop")!.title).toContain("Ctrl+Alt+J");
  type("Help me");
  await act(async()=>button("Send to Pilot")!.click());
  await emit({kind:"guide_approval",action:false,id:"old",preview:"stale",epoch:4});
  await emit({kind:"guide_ended",epoch:4});
  expect(document.querySelector('[role="alertdialog"]')).toBeNull();
  await emit({kind:"guide_approval",action:false,id:"new",preview:"current",epoch:5});
  expect(document.querySelector('[role="alertdialog"]')?.textContent).toContain("current");
});

// A deliberate hold is a pause request, never an approval or a submit.
it.each(["thinking","approval","executing"])("latches Stop before dictation during %s",async phase=>{
  bridge.route.mockResolvedValue({route:"act"});
  type("Calculate 172 times 48");
  await clicked("Send to Pilot");
  const late=result;
  if(phase==="approval")await emit({kind:"guide_approval",id:"press",preview:"Press 7",action:true});
  if(phase==="executing")await emit({kind:"desktop_status",state:"executing",message:"Checking readback"});
  let retire!:()=>void;
  bridge.invoke.mockImplementation(async(cmd,args)=>{
    if(cmd==="pilot_stop")return new Promise<void>(resolve=>{retire=resolve;});
    if(cmd==="pilot_info")return {...info,epoch:6,history:{...history,latest:"Calculate 172 times 48"}};
    if(cmd==="dictate"){id=args.id;return new Promise<string>(resolve=>{transcript=resolve;});}
  });
  await gestures("pointerdown",500);
  expect(calls("pilot_stop")).toHaveLength(1);
  expect(document.querySelector('[role="alertdialog"]')).toBeNull();
  expect(calls("dictate")).toHaveLength(0);
  await act(async()=>{late({message:"Superseded",finished:true});retire();});
  expect(calls("dictate")).toHaveLength(1);
  await emit({id,state:"connecting"},"dictation-state");
  await emit({id,state:"listening"},"dictation-state");
  await emit({id,state:"partial",text:"Use 49"},"dictation-state");
  expect(document.body.textContent).toContain("Use 49");
  expect(field().value).toBe("");
  await gestures("pointerup");
  type("Instead use 50");
  await act(async()=>transcript("Use 49"));
  expect(field().value).toBe("Instead use 50");
  expect(document.body.textContent).not.toContain("Superseded");
  expect(calls("guide_decide")).toHaveLength(0);
  expect(calls("pilot_request")).toHaveLength(1);
  await clicked("Send to Pilot");
  expect(calls("pilot_request").at(-1)?.[1]).toEqual({epoch:6,command:{action:"ask",act:true,text:"Instead use 50"}});
});

it("discards a reviewed frame on handoff and preserves the user's objective without auto dispatch",async()=>{
  let epoch=5;
  bridge.invoke.mockImplementation(async(cmd,args)=>{
    if(cmd==="pilot_info")return {...info,vision:true,epoch,history};
    if(cmd==="pilot_stop")epoch++;
    if(cmd==="pilot_request" && args.command.action==="capture")return {preview:"data:image/png;base64,AA==",message:"Review",pilot:history};
    if(cmd==="pilot_request")return new Promise(resolve=>{result=resolve;});
    if(cmd==="pilot_pick"&&args.id!=null)return;
  });
  await clicked("Stop");
  type("Explain this");
  bridge.route.mockResolvedValue({route:"explain"});
  await clicked("Send to Pilot");
  expect(document.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AA==");
  expect(calls("pilot_request")[0][1].command.action).toBe("capture");
  expect(calls("guide_decide")).toHaveLength(0);
  await clicked("Change window");
  expect(document.querySelector("img")).toBeNull();
  await emit({kind:"pilot_candidate",epoch,id:7,label:"Notepad · PID 15"});
  expect(document.body.textContent).toContain("Notepad");
  await clicked("Use window");
  expect(calls("pilot_pick").at(-1)?.[1]).toEqual({epoch,id:7});
  expect(calls("pilot_request").map(([,args])=>args.command.action)).toEqual(["capture","explain"]);
  await act(async()=>result({message:"Old image"}));
  expect(document.body.textContent).not.toContain("Old image");
  expect(field().value).toBe("Explain this");
});

it("restores the submitted draft during a spoken correction before inspection",async()=>{
  type("Calculate 172 times 48");
  await clicked("Send to Pilot");
  await emit({kind:"guide_approval",id:"inspect",action:false,preview:"Inspect Calculator?"});
  await gestures("pointerdown",500);
  await emit({id,state:"connecting"},"dictation-state");
  await emit({id,state:"listening"},"dictation-state");
  await gestures("pointerup");
  await act(async()=>transcript("Actually use 49"));
  expect(field().value).toBe("Calculate 172 times 48 Actually use 49");
  expect(calls("guide_decide")).toHaveLength(0);
  expect(calls("pilot_request")).toHaveLength(1);
});

it("does not let an old visual request race a newer typed correction",async()=>{
  let retire!:()=>void;
  bridge.invoke.mockImplementation(async cmd=>{
    if(cmd==="pilot_info")return {...info,epoch:6,vision:true};
    if(cmd==="pilot_stop")return new Promise<void>(resolve=>{retire=resolve;});
  });
  await clicked("Stop");
  await act(async()=>retire());
  let routed!:(value:unknown)=>void;
  bridge.route.mockImplementationOnce(()=>new Promise(resolve=>{routed=resolve;}));
  type("Explain this chart");
  await clicked("Send to Pilot");
  type("Just guide me");
  await act(async()=>{routed({route:"explain"});retire();});
  expect(calls("pilot_request")).toHaveLength(0);
  expect(field().value).toBe("Just guide me");
});

it("retains an unapproved correction over older history on the same target",async()=>{
  type("Try 49 instead");
  await clicked("Send to Pilot");
  await emit({kind:"guide_approval",id:"inspect",action:false,preview:"Inspect Calculator?"});
  bridge.invoke.mockImplementation(async cmd=>cmd==="pilot_info"?{...info,epoch:6,history}:undefined);
  await clicked("Stop");
  expect(field().value).toBe("Try 49 instead");
  expect(calls("guide_decide")).toHaveLength(0);
});

it("does not arm the picker over a newer microphone request",async()=>{
  let retire!:()=>void;
  bridge.invoke.mockImplementation(async cmd=>{
    if(cmd==="pilot_info")return {...info,epoch:6};
    if(cmd==="pilot_stop")return new Promise<void>(resolve=>{retire=resolve;});
  });
  await clicked("Change window");
  await gestures("pointerdown",500);
  await act(async()=>retire());
  expect(calls("pilot_pick")).toHaveLength(0);
  expect(calls("dictate")).toHaveLength(1);
  await gestures("pointerup");
});

it("uses one prompt for a mouse request and still stops without approving",async()=>{
  for (const label of ["Guide","Act","Mouse","Visual guide","Locate"]) expect(button(label)).toBeUndefined();
  bridge.route.mockResolvedValue({route:"mouse"});
  type("Use my mouse to select the radio button");
  await clicked("Send to Pilot");
  expect(bridge.route).toHaveBeenCalledExactlyOnceWith({epoch:5,command:{action:"route",text:"Use my mouse to select the radio button"}});
  expect(calls("pilot_request").at(-1)?.[1].command).toEqual({action:"mouse",text:"Use my mouse to select the radio button"});
  await emit({kind:"guide_approval",action:true,id:"mouse",preview:"Move and click this radio button"});
  expect(button("Approve click")).toBeTruthy();
  await clicked("Stop");
  expect(calls("guide_decide")).toHaveLength(0);
});

it("routes ordinary Chrome prompts to the extension without exposing a mouse or a competing approval",async()=>{
  bridge.invoke.mockImplementation(async cmd=>{
    if(cmd==="pilot_info")return {...info,target:"chrome.exe",chrome:true};
    if(cmd==="pilot_request")return new Promise(resolve=>{result=resolve;});
  });
  await clicked("Stop");
  expect(button("Mouse")).toBeUndefined();
  bridge.route.mockResolvedValue({route:"act"});
  type("Open a new tab");
  await clicked("Send to Pilot");
  expect(document.body.textContent).toContain("main J.A.R.V.I.S.");
  expect(calls("pilot_request").at(-1)?.[1].command).toEqual({action:"ask",act:true,text:"Open a new tab"});
  await emit({kind:"pilot_paused"});
  await act(async()=>result({message:"late response"}));
  expect(document.body.textContent).not.toContain("late response");
  expect(calls("guide_decide")).toHaveLength(0);
});

it("automatically asks for separate visual review on the same prompt without sending the image itself",async()=>{
  bridge.invoke.mockImplementation(async (cmd,payload)=>{
    if(cmd==="pilot_info")return {...info,vision:true};
    if(cmd==="pilot_request"){
      if(payload.command.action==="capture")return {preview:"data:image/png;base64,AA==",message:"Review"};
      return new Promise(resolve=>{result=resolve;});
    }
  });
  await clicked("Stop");
  bridge.route.mockResolvedValue({route:"locate"});
  type("Where is the checkbox in this image?");
  await clicked("Send to Pilot");
  expect(calls("pilot_request").map(([,args])=>args.command)).toEqual([{action:"capture"},{action:"locate",text:"Where is the checkbox in this image?"}]);
  await emit({kind:"guide_approval",action:false,id:"picture",preview:"Send this image?"});
  expect(document.querySelector('[role="alertdialog"] img')).toBeTruthy();
  expect(calls("guide_decide")).toHaveLength(0);
  await clicked("Deny");
  expect(bridge.invoke).toHaveBeenCalledWith("guide_decide",{id:"picture",allow:false});
  expect(document.querySelector("img")).toBeNull();
});

it("rejects invalid routing without falling back to an inspection",async()=>{
  bridge.route.mockResolvedValue({route:"approve"});
  type("Help");
  await clicked("Send to Pilot");
  expect(calls("pilot_request")).toHaveLength(0);
  expect(field().value).toBe("Help");
  expect(document.querySelector('[role="alert"]')).toBeTruthy();
});

it("never switches a failed action to a screenshot or retries it",async()=>{
  bridge.route.mockResolvedValue({route:"act"});
  bridge.invoke.mockImplementation(async cmd=>{
    if(cmd==="pilot_info")return {...info,vision:true};
    if(cmd==="pilot_request")throw "Stale target";
  });
  type("Press seven");
  await clicked("Send to Pilot");
  expect(document.body.textContent).toContain("Stale target");
  expect(calls("pilot_request")).toHaveLength(1);
  expect(calls("guide_decide")).toHaveLength(0);
  expect(button("Switch to visual guide")).toBeUndefined();
});

it.each(["act","mouse","locate","explain"])("does not dispatch a %s choice without launch access",async route=>{
  bridge.invoke.mockImplementation(async cmd=>cmd==="pilot_info"?{...info,control:false,vision:false}:undefined);
  await clicked("Stop");
  bridge.route.mockResolvedValue({route});
  type("Help with this");
  await clicked("Send to Pilot");
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("disabled");
  expect(calls("pilot_request")).toHaveLength(0);
  expect(calls("guide_decide")).toHaveLength(0);
});

it("drops a delayed action choice after emergency stop and ignores reviews while choosing",async()=>{
  let resolve!:(value:unknown)=>void;
  bridge.route.mockImplementationOnce(()=>new Promise(done=>{resolve=done;}));
  type("Open the next tab");
  await clicked("Send to Pilot");
  await emit({kind:"guide_approval",action:false,id:"no",preview:"Ignore"});
  expect(button("Approve once")).toBeUndefined();
  await emit({kind:"pilot_paused"});
  await act(async()=>resolve({route:"act"}));
  expect(calls("pilot_request")).toHaveLength(0);
  expect(calls("guide_decide")).toHaveLength(0);
  expect(field().value).toBe("Open the next tab");
});

it("sends an explicit Chrome pointer request, with separate session and one-click decisions",async()=>{
  bridge.invoke.mockImplementation(async cmd=>{
    if(cmd==="pilot_info")return {...info,target:"chrome.exe",chrome:true};
    if(cmd==="pilot_request")return new Promise(resolve=>{result=resolve;});
  });
  await clicked("Stop");
  bridge.route.mockResolvedValue({route:"mouse"});
  const text="Use my mouse to open a new tab";
  type(text);
  await clicked("Send to Pilot");
  expect(calls("pilot_request").at(-1)?.[1].command).toEqual({action:"mouse",text});
  await emit({kind:"guide_approval",id:"tabs",action:false,preview:"Chrome tabs only"});
  expect(button("Approve for session")).toBeTruthy();
  expect(button("Approve click")).toBeUndefined();
  await emit({kind:"dismiss"});
  await emit({kind:"guide_approval",id:"move",action:true,preview:"Move and click New tab"});
  expect(button("Approve click")).toBeTruthy();
  await clicked("Stop");
  await act(async()=>result({message:"Late mouse result"}));
  expect(calls("guide_decide")).toHaveLength(0);
  expect(calls("pilot_request")).toHaveLength(1);
  expect(document.body.textContent).not.toContain("Late mouse result");
});

it("never converts a blocked physical Chrome click into an extension action",async()=>{
  bridge.invoke.mockImplementation(async cmd=>{
    if(cmd==="pilot_info")return {...info,target:"chrome.exe",chrome:true};
    if(cmd==="pilot_request")throw "Target changed";
  });
  await clicked("Stop");
  bridge.route.mockResolvedValue({route:"mouse"});
  type("Click using my cursor");
  await clicked("Send to Pilot");
  expect(calls("pilot_request").map(([,args])=>args.command.action)).toEqual(["mouse"]);
  expect(document.body.textContent).toContain("Target changed");
});

it("keeps chart export local to a Pilot reply and out of approval controls",async()=>{
  const fixture="```chart\n"+JSON.stringify({title:"Run",type:"bar",labels:["A","B"],series:[{name:"East",values:[1,2]}]})+"\n```";
  type("Compare these values");
  await clicked("Send to Pilot");
  await act(async()=>result({message:fixture,watching:false,finished:true}));
  bridge.invoke.mockClear();
  await clicked("Export");
  expect(document.querySelector(".chart-choices")?.textContent).toContain("Save data as CSV");
  expect(calls("guide_decide")).toHaveLength(0);
  expect(bridge.invoke).not.toHaveBeenCalled();
});
