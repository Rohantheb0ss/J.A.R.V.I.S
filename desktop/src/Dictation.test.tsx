// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { QuickAsk } from "./QuickAsk";

const mock = vi.hoisted(() => ({
  listen: new Map<string, (event:{payload:unknown})=>void>(),
  invoke: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mock.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, fn: (event:{payload:unknown})=>void) => {
    mock.listen.set(name,fn);
    return () => mock.listen.delete(name);
  },
}));
vi.mock("./GlassOrb", () => ({ GlassOrb: () => null }));

let root: Root;
let resolveDraft: (text:string)=>void;
let id:string;
const field = () => document.querySelector<HTMLInputElement>('[aria-label="Quick Ask"]')!;
const button = (name:string) => document.querySelector<HTMLButtonElement>('[aria-label="'+name+'"]');
const click = async(name:string) => {
  expect(button(name)).toBeTruthy();
  await act(async()=>button(name)!.click());
};
function emit(event:string, payload:unknown) {
  act(()=>mock.listen.get(event)?.({payload}));
}

beforeEach(async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  mock.invoke.mockReset().mockImplementation((command,args)=>{
    if(command==="dictate"){
      id=args.id;
      return new Promise<string>(resolve=>{resolveDraft=resolve;});
    }
    return Promise.resolve();
  });
  root=createRoot(document.body.appendChild(document.createElement("div")));
  await act(async()=>root.render(<QuickAsk/>));
  emit("quick-visible",true);
});

afterEach(()=>{
  act(()=>root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("only dictates on request, finishes into an editable draft and never auto-sends",async()=>{
  expect(mock.invoke).not.toHaveBeenCalledWith("dictate",expect.anything());
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field(),"Show me");
    field().dispatchEvent(new Event("input",{bubbles:true}));
  });
  await click("Dictate with Gemini Live");
  emit("quick-dictation-state",{id:"previous",state:"connecting"});
  expect(mock.invoke.mock.calls.some(([cmd])=>cmd==="dictation_ready")).toBe(false);
  emit("quick-dictation-state",{id,state:"connecting"});
  emit("quick-dictation-state",{id,state:"connecting"});
  expect(mock.invoke).toHaveBeenCalledWith("dictation_ready",{id});
  expect(mock.invoke.mock.calls.filter(([cmd])=>cmd==="dictation_ready")).toHaveLength(1);
  emit("quick-dictation-state",{id:"previous",state:"listening"});
  expect(button("Finish dictation")).toBeNull();
  emit("quick-dictation-state",{id,state:"listening"});
  expect(button("Send")?.disabled).toBe(true);
  await click("Finish dictation");
  expect(mock.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:true});
  await act(async()=>resolveDraft("how to multiply"));
  expect(field().value).toBe("Show me how to multiply");
  expect(mock.invoke.mock.calls.some(([cmd])=>cmd==="dispatch")).toBe(false);
  await click("Send");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"ask",text:"Show me how to multiply"}});
});

it("drops late transcripts on cancellation and hide without losing the typed draft",async()=>{
  await click("Dictate with Gemini Live");
  const stale=resolveDraft;
  await click("Cancel dictation");
  expect(mock.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:false});
  await click("Dictate with Gemini Live");
  await act(async()=>stale("ignored"));
  expect(field().value).toBe("");
  emit("quick-visible",null);
  expect(mock.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:false});
  await act(async()=>resolveDraft("ignored too"));
  emit("quick-visible",false);
  expect(field().value).toBe("");
  expect(button("Dictate with Gemini Live")?.disabled).toBe(false);
});

it("cancels a stalled dictation once and ignores its late result",async()=>{
  vi.useFakeTimers();
  await click("Dictate with Gemini Live");
  act(()=>vi.advanceTimersByTime(90_000));
  expect(mock.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:false});
  expect(document.body.textContent).toContain("timed out");
  await act(async()=>resolveDraft("late"));
  expect(field().value).toBe("");
  expect(mock.invoke.mock.calls.filter(([cmd])=>cmd==="dictation_control")).toHaveLength(1);
});

it("discards speech from the old profile before it can enter a new draft",async()=>{
  await click("Dictate with Gemini Live");
  emit("assistant",{kind:"profile_changed"});
  await act(async()=>resolveDraft("private"));
  expect(field().value).toBe("");
  expect(mock.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:false});
});

it("keeps the typed draft and restores the mic on a failed voice connection",async()=>{
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field(),"Keep this");
    field().dispatchEvent(new Event("input",{bubbles:true}));
  });
  mock.invoke.mockRejectedValueOnce("Check your Gemini settings.");
  await click("Dictate with Gemini Live");
  expect(field().value).toBe("Keep this");
  expect(button("Dictate with Gemini Live")?.disabled).toBe(false);
  expect(document.body.textContent).toContain("Check your Gemini settings.");
});

it("cannot arm a delayed recorder after hiding or cancelling, even on immediate reopen",async()=>{
  await click("Dictate with Gemini Live");
  const stale=mock.listen.get("quick-dictation-state")!;
  const previous=id;
  emit("quick-visible",null);
  emit("quick-visible",true);
  await click("Dictate with Gemini Live");
  act(()=>stale({payload:{id:previous,state:"connecting"}}));
  emit("quick-dictation-state",{id:previous,state:"connecting"});
  await click("Cancel dictation");
  expect(mock.invoke.mock.calls.some(([cmd])=>cmd==="dictation_ready")).toBe(false);
});

it("ends dictation when the local microphone handshake is rejected",async()=>{
  await click("Dictate with Gemini Live");
  mock.invoke.mockRejectedValueOnce("expired");
  await act(async()=>mock.listen.get("quick-dictation-state")!({payload:{id,state:"connecting"}}));
  expect(button("Dictate with Gemini Live")?.disabled).toBe(false);
  expect(mock.invoke).toHaveBeenCalledWith("dictation_control",{id,finish:false});
  await act(async()=>resolveDraft("must be ignored"));
  expect(field().value).toBe("");
});
