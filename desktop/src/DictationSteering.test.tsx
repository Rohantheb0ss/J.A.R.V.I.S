// @vitest-environment jsdom
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Dictation, type DictationHandle } from "./Dictation";

type Listener = (event:{payload:unknown})=>void;
const bridge = vi.hoisted(()=>({ invoke:vi.fn(), listeners:new Set<Listener>() }));
vi.mock("@tauri-apps/api/core",()=>({invoke:bridge.invoke}));
vi.mock("@tauri-apps/api/event",()=>({
  listen: async (_:string,fn:Listener,options:{target:string})=>{
    expect(options.target).toBe("ink");
    bridge.listeners.add(fn);
    return ()=>bridge.listeners.delete(fn);
  },
}));

const mic=createRef<DictationHandle>();
const draft=vi.fn(), partial=vi.fn(), error=vi.fn(), pause=vi.fn();
let root:Root, retire:(ok:boolean)=>void, finish:(text:string)=>void, id:string;

beforeEach(async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  vi.clearAllMocks();
  pause.mockImplementation(()=>new Promise<boolean>(resolve=>{ retire=resolve; }));
  bridge.invoke.mockImplementation(async(cmd,args)=>{
    if(cmd==="dictate"){
      id=args.id;
      return new Promise<string>(resolve=>{ finish=resolve; });
    }
  });
  root=createRoot(document.body.appendChild(document.createElement("div")));
  await act(async()=>root.render(<Dictation ref={mic} beforeStart={pause}
    onDraft={draft} onPartial={partial} onError={error}/>));
});
afterEach(()=>{
  act(()=>root.unmount());
  expect(bridge.listeners.size).toBe(0);
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});
function emit(state:string,text?:string,owner=id) {
  act(()=>bridge.listeners.forEach(fn=>fn({payload:{id:owner,state,text}})));
}
async function begin(){
  act(()=>mic.current!.hold(1));
  await act(async()=>retire(true));
  emit("connecting");
  emit("listening");
}

it("signals pause on the deliberate hold and drops a release before retirement",async()=>{
  act(()=>{
    mic.current!.hold(1);
    expect(pause).toHaveBeenCalledTimes(1);
    mic.current!.hold(2);
    mic.current!.release(1,true);
  });
  await act(async()=>retire(true));
  expect(pause).toHaveBeenCalledTimes(1);
  expect(bridge.listeners.size).toBe(0);
  expect(bridge.invoke).not.toHaveBeenCalled();
  expect(draft).not.toHaveBeenCalled();
});

it("refuses a mic click if the native pause failed",async()=>{
  act(()=>document.querySelector("button")!.click());
  expect(pause).toHaveBeenCalledTimes(1);
  await act(async()=>retire(false));
  expect(bridge.invoke).not.toHaveBeenCalled();
  expect(document.querySelector('[aria-label="Cancel dictation"]')).toBeNull();
});

it("keeps partial speech provisional and finalizes only once for the current held gesture",async()=>{
  await begin();
  emit("partial","yes","stale");
  emit("partial","use");
  emit("partial","use 49");
  emit("partial","use");
  expect(partial.mock.calls).toEqual([["use"],["use 49"]]);
  expect(draft).not.toHaveBeenCalled();
  expect(bridge.listeners.size).toBe(1);
  act(()=>{
    mic.current!.release(2,true);
    mic.current!.release(1,true);
    mic.current!.release(1,true);
  });
  await act(async()=>finish("use 49 instead"));
  expect(draft.mock.calls).toEqual([["use 49 instead"]]);
  expect(partial).toHaveBeenLastCalledWith("");
  expect(bridge.invoke.mock.calls.map(([name])=>name)).toEqual(["dictate","dictation_ready","dictation_control"]);
  expect(bridge.listeners.size).toBe(0);
});

it("cancels a processing correction and rejects late speech across a new microphone session",async()=>{
  await begin();
  const oldId=id, late=finish, previous=[...bridge.listeners][0];
  emit("partial","discard");
  act(()=>mic.current!.release(1,true));
  act(()=>mic.current!.cancel());
  expect(partial).toHaveBeenLastCalledWith("");
  await begin();
  emit("partial","keep");
  act(()=>previous({payload:{id:oldId,state:"partial",text:"stale"}}));
  await act(async()=>late("discard"));
  expect(partial).toHaveBeenLastCalledWith("keep");
  expect(draft).not.toHaveBeenCalled();
  expect(bridge.listeners.size).toBe(1);
});
