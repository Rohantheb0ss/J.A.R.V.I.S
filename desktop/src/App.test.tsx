// @vitest-environment jsdom
import { it, expect, vi, beforeEach, afterEach, describe } from "vitest";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { App, type Update } from "./App";
import * as video from "./video";
import lessons from "./lessons.json";
import type { Diagram } from "./Diagram";
import { QuickAsk } from "./QuickAsk";
import { Illustration, sampleDiagram } from "./Diagram";
const mock = vi.hoisted(() => ({
  invoke: vi.fn(async () => [10, 20]),
  hooks: new Map<string, (event: { payload: Update }) => void>(),
  targets: new Map<string, string | undefined>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mock.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, f: (evt: { payload: Update }) => void, options?: { target: string }) => {
    mock.hooks.set(name, f);
    mock.targets.set(name, options?.target);
    return () => {
      mock.targets.delete(name);
      mock.hooks.delete(name);
    };
  },
}));
let root: Root;
describe("cinematic interactions", () => {
  it("does not queue completed work to animate after reduced motion is turned off", async()=>{
    await click("Tasks");
    const t={kind:"task" as const,id:"paused",steps:[{tool:"calculate",label:"Count",state:"verified",historical:false}]};
    update({...t,state:"running"});
    act(()=>mock.hooks.get("tauri://resize")!({payload:{width:0,height:0} as unknown as Update}));
    update({...t,state:"completed"});
    act(()=>mock.hooks.get("tauri://resize")!({payload:{width:920,height:700} as unknown as Update}));
    expect(document.querySelector(".finish-lap")).toBeNull();
    expect(document.querySelector(".task-signal .lucide-check")).toBeTruthy();
  });

  it("gives prompt focus one pulse without resubmitting on IME composition", async () => {
    const input=document.querySelector<HTMLInputElement>('[aria-label="Command"]')!;
    act(()=>input.focus());
    const rim=input.closest("form")!.querySelector(".focus-lap");
    expect(rim).toBeTruthy();
    act(()=>{
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(input,"hello");
      input.dispatchEvent(new Event("input",{bubbles:true}));
      input.dispatchEvent(new CompositionEvent("compositionstart",{bubbles:true}));
      input.form!.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));
    });
    expect(input.closest("form")!.querySelector(".focus-lap")).toBe(rim);
    expect(input.value).toBe("hello");
    act(()=>input.dispatchEvent(new CompositionEvent("compositionend",{bubbles:true})));
    await click("Send");
    expect(button("Cancel")).toBeTruthy();
    update({kind:"delta",text:"One"});
    const first=document.querySelector(".message:last-of-type");
    update({kind:"delta",text:" answer"});
    update({kind:"answer",text:"One answer",usage:"usage fixture"});
    expect(document.querySelector(".message:last-of-type")).toBe(first);
    expect(document.querySelectorAll(".message")).toHaveLength(2);
    update({kind:"busy",active:false});
    expect(button("Send")).toBeTruthy();
  });

  it("plays one completion only on a live fully verified transition",async()=>{
    await click("Tasks");
    const step={tool:"calculate",label:"Calculate",state:"verified",historical:false};
    const task={kind:"task",id:"m1",state:"completed",steps:[step]} as const;
    const done={...task,steps:[step]};
    update({...done,state:"running",steps:[{...step,state:"running"}]});
    expect(document.querySelector('.step[aria-current="step"]')).toBeTruthy();
    update(done);
    const lap=document.querySelector(".finish-lap");
    expect(lap).toBeTruthy();
    update(done);
    expect(document.querySelector(".finish-lap")).toBe(lap);
    await click("Home"); await click("Tasks");
    expect(document.querySelector(".finish-lap")).toBeNull();
    for(const [i,patch] of [{partial:true},{historical:true},{state:"blocked"},{state:"uncertain"},{state:"cancelled"}].entries()){
      update({...done,id:String(i),state:"running"});
      update({...done,id:String(i),steps:[{...step,...patch}]});
      expect(document.querySelector(".finish-lap")).toBeNull();
    }
  });

  it("acknowledges only the matching broker response and never echoes previews",async()=>{
    update({kind:"permission",id:"m2",path:"Secret fixture",seconds:45});
    await click("Deny");
    update({kind:"decision",id:"other",accepted:true,allow:true});
    expect(document.querySelector(".decision-note")).toBeNull();
    update({kind:"decision",id:"m2",accepted:true,allow:false});
    expect(document.querySelector(".decision-note")?.textContent).toContain("denied");
    expect(document.body.textContent).not.toContain("Secret fixture");
    update({kind:"permission",id:"m3",path:"Next",seconds:45});
    await click("Approve once");
    update({kind:"decision",id:"m3",accepted:false,allow:true});
    expect(document.querySelector(".decision-note")?.textContent).toContain("expired");
  });

  it("previews themes without saving, and never says Saved on failure",async()=>{
    await click("Settings");
    const pick=button("Blue / Tangerine");
    const before=localStorage.getItem("display.liquid-glass");
    act(()=>pick.focus());
    expect(document.querySelector("main")?.dataset.theme).toBe("1");
    expect(localStorage.getItem("display.liquid-glass")).toBe(before);
    act(()=>pick.blur());
    expect(document.querySelector("main")?.dataset.theme).toBe("0");
    await click("Blue / Tangerine");
    expect(document.querySelector(".save-note")?.textContent).toContain("Saved");
    vi.spyOn(Storage.prototype,"setItem").mockImplementation(()=>{throw new Error("full");});
    await click("Purple / Solar");
    expect(document.querySelector(".save-note")?.textContent).toContain("not saved");
  });

  it("allows Retry only when voice failed and is off",async()=>{
    update({kind:"voice",state:"disconnected"});
    expect(button("Retry voice")).toBeUndefined();
    update({kind:"voice",state:"off"});
    update({kind:"voice_error",message:"Audio unavailable"});
    await click("Retry voice");
    expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"voice"}});
    expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"talk"}});
  });

  it("keeps the interactive gallery separate from assistant state and storage",async()=>{
    await click("Settings");
    const count=mock.invoke.mock.calls.length;
    const read=mockImageRead();
    const before=JSON.stringify(localStorage);
    await click("Preview interactions");
    await act(async()=>transfer(document.querySelector("dialog")!,"drop",[imageFile("demo.png")]));
    expect(read).not.toHaveBeenCalled();
    await click("Approval");
    await click("Simulate denial");
    expect(document.querySelector("dialog")?.textContent).toContain("denied");
    await click("Timetable");
    const field=document.querySelector<HTMLInputElement>('.interaction-demo input[type=time]')!;
    act(()=>{
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,"10:00");
      field.dispatchEvent(new Event("input",{bubbles:true}));
    });
    expect(document.querySelector(".interaction-demo")?.textContent).toContain("10:00");
    await click("Tasks demo"); await click("Finish example");
    expect(document.querySelector(".finish-lap")).toBeTruthy();
    await click("Done");
    expect(mock.invoke.mock.calls.length).toBe(count);
    expect(JSON.stringify(localStorage)).toBe(before);
  });
});
describe("cinematic orb", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });
  const control = () => button("Focus prompt");
  const gesture = (kind: string, x = 10) => act(() => {
    const event = Object.assign(new MouseEvent(kind, { bubbles: true, clientX: x }), {pointerId: 5, isPrimary: true});
    control().dispatchEvent(event);
  });
  const hold = () => {
    gesture("pointerdown");
    act(() => vi.advanceTimersByTime(500));
  };
  const calls = () => (mock.invoke.mock.calls as unknown as [string, { input?: { kind: string, id?: number } }][])
    .filter(([cmd, args]) => cmd === "dispatch" && args.input?.kind !== "ready").map(([, args]) => args.input!);

  it("focuses the actual prompt on short release and keyboard activation without recording", () => {
    const field = document.querySelector<HTMLInputElement>("[aria-label=Command]")!;
    gesture("pointerdown");
    act(() => vi.advanceTimersByTime(350));
    gesture("pointerup");
    expect(document.activeElement).toBe(field);
    field.blur();
    act(() => control().click());
    expect(document.activeElement).toBe(field);
    act(() => vi.advanceTimersByTime(600));
    expect(calls()).toEqual([]);
  });

  it("connects once, waits for Ready and finishes only its own hold once", () => {
    hold();
    expect(calls()).toEqual([{kind:"voice"}]);
    update({kind:"busy",active:true});
    update({kind:"voice",state:"connecting"});
    expect(document.querySelector(".orb.listening")).toBeNull();
    update({kind:"voice",state:"ready"});
    update({kind:"voice",state:"ready"});
    update({kind:"voice",state:"listening"});
    expect(document.querySelector(".orb.listening")).toBeTruthy();
    gesture("pointerup");
    gesture("lostpointercapture");
    expect(calls()).toEqual([{kind:"voice"},{kind:"hold_start",id:expect.any(Number)},{kind:"hold_finish",id:calls()[1].id}]);
  });

  it("cannot start capture on delayed readiness, voice error or a drag", () => {
    hold();
    gesture("pointerup");
    update({kind:"voice",state:"ready"});
    gesture("pointerdown");
    gesture("pointermove", 50);
    act(() => vi.advanceTimersByTime(700));
    update({kind:"voice",state:"off"});
    hold();
    update({kind:"voice_error",message:"Audio unavailable"});
    update({kind:"voice",state:"ready"});
    expect(document.body.textContent).toContain("Audio unavailable");
    expect(calls().map(c=>c.kind)).toEqual(["voice","voice"]);
  });

  it.each(["blur","pointercancel","lostpointercapture","Escape","unmount","hide","approval"])("withdraws an active hold on %s", async reason => {
    update({kind:"voice",state:"ready"});
    hold();
    if (reason==="unmount") await act(async()=>root.render(null));
    else if (reason==="blur") act(()=>{window.dispatchEvent(new Event("blur"));});
    else if (reason==="Escape") act(()=>{window.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape"}));});
    else if (reason==="hide") act(()=>{
      vi.spyOn(document,"hidden","get").mockReturnValue(true);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    else if (reason==="approval") {
      update({kind:"permission",id:"protected",path:"test",seconds:30});
      expect(document.querySelector(".orb.approval")).toBeTruthy();
      expect(control().disabled).toBe(true);
    }
    else gesture(reason);
    expect(calls()).toEqual([{kind:"hold_start",id:expect.any(Number)},{kind:"hold_cancel",id:calls()[0].id}]);
  });

  it("leaves a manual recording alone through release and the next Ready event", () => {
    update({kind:"voice",state:"listening"});
    hold();
    update({kind:"voice",state:"ready"});
    gesture("pointerup");
    expect(calls()).toEqual([]);
  });

  it("keeps text and hold-to-talk available after pairing without disconnecting Chrome", () => {
    update({kind:"chrome",status:"reconnecting"});
    expect(button("Start voice").disabled).toBe(true);
    update({kind:"chrome",status:"connected"});
    expect(button("Start voice").disabled).toBe(false);
    expect(document.body.textContent).not.toContain("Disconnect Chrome in Settings");
    act(() => control().click());
    expect(document.activeElement?.ariaLabel).toBe("Command");
    expect(calls()).toEqual([]);
    hold();
    gesture("pointerup");
    expect(calls()).toEqual([{kind:"voice"}]);
  });

  it("requests a folder review separately from Chrome only after pairing settles", async () => {
    await click("Files");
    update({kind:"chrome",status:"pairing"});
    const field=document.querySelector<HTMLInputElement>('[aria-label="Folder path"]')!;
    const path="C:\\fixture";
    act(()=>{
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,path);
      field.dispatchEvent(new Event("input",{bubbles:true}));
    });
    expect(button("Review folder").disabled).toBe(true);
    update({kind:"chrome",status:"connected"});
    expect(button("Review folder").disabled).toBe(false);
    await click("Review folder");
    expect(calls()).toEqual([{kind:"folder",path}]);
    update({kind:"permission",id:"scope",path,seconds:30});
    expect(button("Approve once")).toBeTruthy();
    expect(document.querySelector("dialog")?.textContent).not.toContain("Approve for session");
  });

  it("offers Gemini setup without starting voice", () => {
    update({kind:"gemini_configured", status:missingKey});
    hold();
    expect(document.body.textContent).toContain("Gemini Live needs an API key");
    expect(calls()).toEqual([]);
  });

  it("keeps one renderer through the first text and subsequent chunks", async () => {
    const orb = document.querySelector(".welcome .glass-orb")!;
    const input = document.querySelector<HTMLInputElement>("[aria-label=Command]")!;
    act(()=>{
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(input,"hello");
      input.dispatchEvent(new Event("input",{bubbles:true}));
    });
    await click("Send");
    expect(document.querySelector(".welcome .thinking")).toBe(orb);
    update({kind:"delta",text:"Hello"});
    update({kind:"delta",text:" there"});
    expect(document.querySelector("aside .streaming")).toBe(orb);
    expect(document.querySelectorAll(".glass-orb")).toHaveLength(1);
    expect(document.body.textContent).toContain("Hello there");
    update({kind:"answer",text:"Done",usage:"fixture"});
    update({kind:"busy",active:false});
    expect(document.querySelector("aside .idle")).toBe(orb);
    expect(mock.hooks.size).toBe(6);
  });

  it("previews simulated phases without dispatching, even in reduced motion", async () => {
    await click("Settings");
    const toggle = [...document.querySelectorAll("label")].find(t=>t.textContent?.trim()==="Reduce motion")!.querySelector("input")!;
    act(()=>toggle.click());
    await click("Blue / Tangerine");
    await click("Preview orb");
    await click("Listening");
    expect(document.querySelector('main[data-theme="1"][data-reduced="true"] dialog .orb.listening')).toBeTruthy();
    await click("Thinking");
    expect(document.querySelector("dialog .orb.thinking")).toBeTruthy();
    await click("Prompt pulse");
    expect(document.querySelector(".orb-pulse")).toBeNull();
    await click("Done");
    expect(document.querySelector(".orb-demo")).toBeNull();
    expect(calls()).toEqual([]);
  });
});
it("pauses main window motion only while Windows reports a zero-sized surface", () => {
  const resize = (width: number, height: number) => act(() => {
    mock.hooks.get("tauri://resize")!({payload: {width, height} as unknown as Update});
  });
  const command = document.querySelector(".command")!;
  const saved = JSON.stringify(localStorage);
  expect(command.getAttribute("data-reduced")).toBe("false");
  resize(0, 0);
  expect(command.getAttribute("data-reduced")).toBe("true");
  resize(1130, 750);
  expect(command.getAttribute("data-reduced")).toBe("false");
  expect(JSON.stringify(localStorage)).toBe(saved);
});


it("opts into Chrome reconnection without saving a code or a grant in the UI", async () => {
  await click("Settings");
  const remember = document.querySelector<HTMLInputElement>(".chrome-remember input")!;
  expect(remember.checked).toBe(false);
  act(() => remember.click());
  await click("Connect Chrome");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {input:{kind:"connect_chrome",remember:true}});
  update({kind:"chrome",status:"reconnecting"});
  expect(document.querySelector('[aria-label="Private pairing code"]')).toBeNull();
  expect(document.querySelector("dialog")).toBeNull();
  await click("Cancel pairing");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {input:{kind:"disconnect_chrome"}});
});
it("isolates voice review from Chrome and requires an explicit one-time decision", async () => {
  update({kind:"chrome",status:"connected"});
  const preview = "Calculate 172 × 48 <approve>";
  update({kind:"voice_approval",id:"voice-1",seconds:30,preview});
  const dialog = document.querySelector("dialog")!;
  expect(dialog.textContent).toContain("Run this read-only voice task?");
  expect(dialog.textContent).toContain("Gemini Live receives the result");
  expect(dialog.querySelector('[aria-label="Voice task preview"]')?.textContent).toBe(preview);
  expect(dialog.textContent).not.toContain("Approve for session");
  expect(document.activeElement?.textContent).toContain("Deny");
  await click("Deny");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"voice-1",allow:false}});
  update({kind:"voice_approval",id:"voice-2",seconds:30,preview});
  await click("Approve once");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"voice-2",allow:true}});
});

it("keeps pairing private and distinguishes session access from an exact Chrome action",async()=>{
  await click("Settings");
  await click("Connect Chrome");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"connect_chrome",remember:false}});
  const code="a".repeat(32);
  update({kind:"chrome",status:"pairing",code});
  expect(document.querySelector<HTMLInputElement>('[aria-label="Private pairing code"]')?.value).toBe(code);
  expect(JSON.stringify(localStorage)).not.toContain(code);
  update({kind:"chrome",status:"connected"});
  expect(document.body.textContent).not.toContain("Voice and folder tools pause");
  expect(document.body.textContent).toContain("Gemini 4 Live can delegate read-only tasks with your approval");
  expect(document.body.textContent).toContain("Circle & explain works while Chrome stays connected");
  expect(document.body.textContent).not.toContain("Disconnect Chrome first for live guidance");
  expect(document.body.textContent).toContain("Guide this app");
  expect(document.body.textContent).not.toContain("Control-label guides require Chrome to be disconnected");
  expect(document.querySelector('[aria-label="Private pairing code"]')).toBeNull();
  update({kind:"chrome_approval",id:"list",seconds:60,session:true,preview:"List HTTPS tabs"});
  expect(document.querySelector("dialog")?.textContent).toContain("List HTTPS tabs");
  await click("Approve for session");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"list",allow:true}});
  update({kind:"chrome_approval",id:"click",seconds:60,session:false,preview:"Chrome click https://example.org"});
  expect(document.querySelector("dialog")?.textContent).toContain("Approve once");
  await click("Deny");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"click",allow:false}});
  await click("Disconnect Chrome");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"disconnect_chrome"}});
});


it("lights shortcut caps only in Settings without invoking shortcuts or reflecting typed text",async()=>{
  await click("Settings");
  const caps=()=>[...document.querySelectorAll("#shortcuts kbd[data-down]")].map(k=>k.textContent);
  const press=(key:string,type="keydown",target:EventTarget=window)=>
    target.dispatchEvent(new KeyboardEvent(type,{key,bubbles:true,cancelable:true}));
  mock.invoke.mockClear();
  expect(press("Control")).toBe(true);
  expect(caps()).toEqual(["Ctrl","Ctrl"]);
  press(" ");
  expect(caps()).toEqual(["Ctrl","Space","Ctrl"]);
  press("Control","keyup");
  expect(caps()).toEqual(["Space"]);
  window.dispatchEvent(new Event("blur"));
  expect(caps()).toEqual([]);
  press("d","keydown",document.querySelector('[aria-label="Command"]')!);
  expect(caps()).toEqual([]);
  press("d");
  expect(caps()).toEqual(["D"]);
  document.dispatchEvent(new Event("visibilitychange"));
  expect(caps()).toEqual([]);
  const cap=document.querySelector<HTMLElement>("#shortcuts kbd")!;
  cap.click();
  expect(cap.closest("details")!.open).toBe(true);
  cap.click();
  expect(cap.closest("details")!.open).toBe(false);
  expect(mock.invoke).not.toHaveBeenCalled();
  await click("Home");
  press("Control");
  expect(cap.hasAttribute("data-down")).toBe(false);
});

it("opens Pilot without sending a request and preserves other bindings on conflict or disable",async()=>{
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"pilot",binding:"Ctrl+Alt+P"}});
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"emergency",binding:"Ctrl+Alt+Shift+P"}});
  mock.invoke.mockClear();
  await click("Open Pilot");
  expect(mock.invoke).toHaveBeenCalledExactlyOnceWith("open_pilot");
  await click("Settings");
  const key=document.querySelector<HTMLSelectElement>('[aria-label="Pilot key"]')!;
  act(()=>{
    key.value="D";
    key.dispatchEvent(new Event("change",{bubbles:true}));
  });
  mock.invoke.mockRejectedValueOnce("Already registered");
  await click("Apply Pilot shortcut");
  expect(document.body.textContent).toContain("Already registered");
  expect(localStorage.getItem("pilot.binding")).toBe("Ctrl+Alt+P");
  await click("Disable Pilot");
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"pilot",binding:""}});
  expect(localStorage.getItem("pilot.binding")).toBe("");
  expect(localStorage.getItem("ink.binding")).toBe("Ctrl+Alt+D");
  expect(localStorage.getItem("quick-ask.binding")).toBe("Ctrl+Alt+Space");
  expect(button("Open Pilot").disabled).toBe(true);
});

it("remaps or disables Quick Ask and preserves the saved combination on conflict",async()=>{
  await click("Settings");
  const key=document.querySelector<HTMLSelectElement>('[aria-label="Shortcut key"]')!;
  await act(async()=>{
    key.value="Q";
    key.dispatchEvent(new Event("change",{bubbles:true}));
  });
  mock.invoke.mockRejectedValueOnce("Shortcut in use");
  await click("Apply shortcut");
  expect(document.body.textContent).toContain("Shortcut in use");
  expect(localStorage.getItem("quick-ask.binding")).toBe("Ctrl+Alt+Space");
  await click("Apply shortcut");
  expect(localStorage.getItem("quick-ask.binding")).toBe("Ctrl+Alt+Q");
  await click("Disable Quick Ask");
  expect(localStorage.getItem("quick-ask.binding")).toBe("");
});

it("shows a Quick Ask exchange once when Rust emits it to both windows", async () => {
  const emit = (event: Update) => {
    for (const label of ["quick", "main"]) {
      const target = mock.targets.get("assistant");
      if (!target || target === label) update(event);
    }
  };
  emit({kind:"quick_sent",text:"Weather question"});
  emit({kind:"delta",text:"One reply"});
  expect(document.body.textContent?.split("One reply")).toHaveLength(2);
  emit({kind:"answer",text:"One reply",usage:"1 tool request"});
  expect(document.body.textContent?.split("Weather question")).toHaveLength(2);
  expect(document.body.textContent?.split("One reply")).toHaveLength(2);
  await act(async()=>root.render(null));
  await act(async()=>root.render(<QuickAsk/>));
  expect(mock.targets.get("assistant")).toBe("quick");
});

it("opens the shared conversation and confines exact decisions to the main dialog",async()=>{
  update({kind:"quick_sent",text:"Synthetic quick question"});
  update({kind:"answer",text:"**Synthetic answer**",usage:""});
  expect(document.body.textContent).toContain("Synthetic quick question");
  expect(document.body.textContent).toContain("Synthetic answer");
  update({kind:"google_approval",id:"bound",seconds:60,preview:"Exact appointment",write:true});
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"block",blocked:true}});
  expect(document.querySelector("dialog")?.textContent).toContain("Exact appointment");
  await click("Deny");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"bound",allow:false}});
});

it("keeps a hidden draft, streams the shared reply and cancels only on an explicit click",async()=>{
  await act(async()=>root.render(null));
  await act(async()=>root.render(<QuickAsk/>));
  const show=(above:boolean|null)=>act(()=>mock.hooks.get("quick-visible")!({payload:above as unknown as Update}));
  localStorage.setItem("display.liquid-glass",JSON.stringify({reduced:true}));
  show(true);
  const field=document.querySelector<HTMLInputElement>('[aria-label="Quick Ask"]')!;
  expect(document.activeElement).toBe(field);
  expect(document.querySelector(".command")?.getAttribute("data-reduced")).toBe("true");
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,"fixture");
    field.dispatchEvent(new Event("input",{bubbles:true}));
    field.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape",bubbles:true}));
  });
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"hide"}});
  show(null);
  expect(document.querySelector("canvas")).toBeNull();
  show(false);
  expect(document.querySelector<HTMLInputElement>("input")?.value).toBe("fixture");
  mock.invoke.mockClear();
  act(()=>{
    const form=document.querySelector("form")!;
    form.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));
    form.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));
  });
  expect(mock.invoke.mock.calls.filter(args=>(args as unknown[])[0]==="dispatch")).toHaveLength(1);
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"ask",text:"fixture"}});
  update({kind:"quick_sent",text:"fixture"});
  update({kind:"busy",active:true});
  update({kind:"delta",text:"**Hel"});
  expect(document.body.textContent).toContain("Hel");
  await click("Hide");
  show(null);
  update({kind:"answer",text:"**Hello**",usage:""});
  update({kind:"task",id:"1",objective:"Test task",state:"running",steps:[]});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"cancel"}});
  show(true);
  expect(document.querySelector("strong")?.textContent).toBe("Hello");
  expect(document.body.textContent).toContain("Test task");
  await click("Cancel");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"cancel"}});
  await click("Open in J.A.R.V.I.S.");
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"open"}});
  update({kind:"profile_changed"});
  expect(document.body.textContent).not.toContain("Hello");
  expect(document.body.textContent).not.toContain("Test task");
});

const missingKey = { source:"missing", saved:false, unreadable:false } as const;
const storedKey = { source:"saved", saved:true, unreadable:false } as const;
const keySetup = { kind:"ready", model:"test", effort:"medium", details:true, folders:true, web:true } as const;

it("keeps the Gemini key out of conversation, display preferences and visible errors", async () => {
  update({ kind: "ready", model: "test", effort: "medium", details: true, folders: true, gemini: missingKey });
  await click("Start voice");
  const field = document.querySelector<HTMLInputElement>('[aria-label="Gemini API key"]')!;
  expect(field.type).toBe("password");
  field.value = "fixture-only-key";
  await click("Use for session");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "set_gemini_key", key: "fixture-only-key", remember: false } });
  expect(field.value).toBe("");
  expect(localStorage["display.liquid-glass"]).not.toContain("fixture-only-key");
  update({kind:"gemini_configured", status:{...missingKey, source:"session"}});
  await click("Start voice");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "voice" } });
  update({kind: "voice_error", message: "Check the Gemini API key and project access."});
  expect(document.body.textContent).toContain("Check the Gemini API key and project access.");
  expect(document.body.textContent).not.toContain("fixture-only-key");
});
it("requests protected storage explicitly and offers removal after a fresh launch", async () => {
  update({...keySetup, web:false, gemini:missingKey});
  await click("Settings");
  const field = document.querySelector<HTMLInputElement>('[aria-label="Gemini API key"]')!;
  field.value = "fixture-persistent-key";
  await click("Save securely");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "set_gemini_key", key: "fixture-persistent-key", remember: true } });
  expect(field.value).toBe("");
  expect(button("Forget saved key")).toBeUndefined();
  update({kind:"gemini_configured", status:storedKey});
  expect(button("Forget saved key")).toBeTruthy();
  update({kind: "ready", model: "test", effort: "medium", details: true, folders: true, gemini: storedKey});
  expect(document.body.textContent).toContain("Key saved on this Windows account");
  expect(localStorage["display.liquid-glass"]).not.toContain("fixture-persistent-key");
  await click("Forget saved key");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "forget_gemini_key" } });
  update({kind:"gemini_configured", status:missingKey});
  expect(button("Forget saved key")).toBeUndefined();
  expect(button("Save securely")).toBeTruthy();
});
it("submits Exa separately, clears the masked field and navigates to Public web without enabling it", async()=>{
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,web:true});
  const status={source:"missing",provider:"exa",saved:false,unreadable:false} as const;
  update({kind:"exa",status,message:null});
  await click("Settings");
  const section=document.querySelector("#exa-heading")!.closest("section")!;
  const control=async(name:string)=>{
    const button=[...section.querySelectorAll("button")].find(b=>b.textContent===name)!;
    await act(async()=>button.click());
  };
  for (const remember of [true,false]) {
    if (!remember) await control("Replace key");
    const field=section.querySelector<HTMLInputElement>('[aria-label="Exa API key"]')!;
    expect(field.type).toBe("password");
    expect(field.autocomplete).toBe("off");
    field.value="synthetic-exa-token";
    await control(remember?"Save securely":"Use for session");
    expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"set_exa_key",key:"synthetic-exa-token",remember}});
    expect(field.value).toBe("");
    update({kind:"exa",status:{...status,saved:true,source:remember?"saved":"session"},message:null});
    expect(section.textContent).toContain(remember?"Key saved on this Windows account":"overrides the saved key");
    expect(section.querySelector("input")).toBeNull();
    expect(document.body.innerHTML+JSON.stringify(localStorage)+JSON.stringify(sessionStorage)).not.toContain("synthetic-exa-token");
  }
  await control("Forget saved key");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"forget_exa_key"}});
  update({kind:"exa",status:{...status,source:"environment"},message:null});
  expect(section.textContent).toContain("EXA_API_KEY");
  update({kind:"exa_check",message:"Exa rejected the API key."});
  expect(section.textContent).toContain("Exa rejected");
  await control("Open Public web");
  expect(button("Enable public web")).toBeTruthy();
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"public_web",enabled:true}});
});

it("reports Exa storage errors without switching Brave or unpairing Chrome",async()=>{
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,web:true});
  update({kind:"chrome",status:"connected"});
  update({kind:"exa",status:{source:"unavailable",provider:"brave",saved:false,unreadable:true},message:"Could not save the Exa key."});
  await click("Settings");
  const panel=document.querySelector('[aria-label="Exa API key"]')!.closest("section")!;
  expect(panel.textContent).toContain("Brave");
  expect(panel.textContent).toContain("Could not save");
  expect(panel.textContent).toContain("unreadable");
  expect(button("Disconnect Chrome")).toBeTruthy();
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"disconnect_chrome"}});
});

it("distinguishes startup, a failed read and no saved key without probing either provider",async()=>{
  await click("Settings");
  const section=document.querySelector("#gemini-heading")!.closest("section")!;
  expect(section.textContent).toContain("Checking key status…");
  expect(section.querySelector("input")).toBeNull();
  update({...keySetup,gemini:{source:"unavailable",saved:false,unreadable:true}});
  expect(section.textContent).toContain("unreadable");
  expect(section.textContent).not.toContain("No saved key");
  update({...keySetup,gemini:{...missingKey,source:"environment"}});
  expect(section.textContent).toContain("GEMINI_API_KEY");
  expect(section.textContent).toContain("No saved key");
  expect(section.querySelector("input")?.type).toBe("password");
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:expect.objectContaining({kind:expect.stringMatching(/voice|public_web|key/)})});
});

for (const provider of ["gemini","exa"] as const) {
  it(provider+" keeps confirmed storage through cancel, failure and replacement until removal succeeds",async()=>{
    update({...keySetup,gemini:storedKey});
    const confirm=(status:typeof missingKey|typeof storedKey|{source:"session"; saved:boolean; unreadable:false})=>
      provider==="gemini"?update({kind:"gemini_configured",status}):update({kind:"exa",status:{provider:"exa",...status},message:null});
    confirm(storedKey);
    update({kind:"chrome",status:"connected"});
    await click("Settings");
    const section=document.querySelector("#"+provider+"-heading")!.closest("section")!;
    const field=()=>section.querySelector<HTMLInputElement>("input");
    const press=async(label:string)=>act(async()=>[...section.querySelectorAll("button")].find(b=>b.textContent===label)!.click());
    const saved=()=>{
      expect(section.textContent).toContain("Key saved on this Windows account");
      expect(section.querySelector("svg.lucide-check")).toBeTruthy();
    };
    saved();
    expect(section.textContent).toContain(provider==="gemini"?"Voice idle":"Public web off");
    if(provider==="exa")expect(section.textContent).toContain("Chrome stays connected");
    expect(field()).toBeNull();
    await press("Replace key");
    expect(field()!.value).toBe("");
    field()!.value="private-cancelled-example";
    await press("Cancel");
    expect(field()).toBeNull();
    expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:expect.objectContaining({kind:"set_"+provider+"_key"})});
    await press("Replace key");
    expect(field()!.value).toBe("");
    field()!.value="fixture-key-failure";
    await press("Save");
    saved();
    expect(field()!.value).toBe("");
    expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"set_"+provider+"_key",key:"fixture-key-failure",remember:true}});
    update({kind:"key_error",provider,message:"Could not save."});
    saved();
    expect(section.textContent).toContain("Could not save.");
    expect(document.body.innerHTML+JSON.stringify(localStorage)+JSON.stringify(sessionStorage)).not.toContain("fixture-key-failure");
    field()!.value="fixture-new-key";
    await press("Save");
    confirm({...storedKey});
    expect(field()).toBeNull();
    saved();
    await press("Forget saved key");
    saved();
    update({kind:"key_error",provider,message:"Could not remove."});
    saved();
    expect(section.textContent).toContain("Could not remove.");
    await press("Forget saved key");
    confirm(missingKey);
    expect(section.textContent).toContain("No saved key");
    expect(field()!.type).toBe("password");
    confirm({...missingKey,source:"session"});
    expect(section.textContent).toContain("Session key");
    expect(section.textContent).toContain("No saved key");
    confirm({...storedKey,source:"session"});
    saved();
    expect(section.textContent).toContain("overrides the saved key");
    expect(section.textContent).toContain("clears both");
  });
}

it("updates service activity separately from storage and ignores rejected dispatch details",async()=>{
  update({...keySetup,gemini:storedKey});
  update({kind:"exa",status:{provider:"exa",...storedKey},message:null});
  await click("Settings");
  update({kind:"public_web",enabled:true});
  update({kind:"voice",state:"listening"});
  expect(document.body.textContent).toContain("Voice listening");
  expect(document.body.textContent).toContain("Public web on");
  update({kind:"voice",state:"off"});
  mock.invoke.mockRejectedValueOnce(new Error("fixture-do-not-display"));
  await click("Forget saved key");
  expect(document.body.textContent).toContain("Could not confirm");
  expect(document.body.textContent).not.toContain("fixture-do-not-display");
  expect(document.body.textContent).toContain("Key saved on this Windows account");
});

it("reviews a bundled skill locally before installing it disabled", async () => {
  await click("Skills");
  const data = { name:"example", description:"Use evidence", version:"1.0.0" };
  const list = { discovery:true, available:[data], installed:[] };
  update({kind:"skills",data:list});
  await click("Review & install");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"skills",request:{action:"example",name:"example"}}});
  update({kind:"skills", data:{...list, review:{id:"review-id",action:"install",name:"example", files:[{path:"SKILL.md",text:"<script>fake()</script>"}]}}});
  expect(document.querySelector(".skill-review code")?.textContent).toBe("<script>fake()</script>");
  expect(document.querySelector(".skill-review script")).toBeNull();
  await click("Install disabled");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"skills",request:{action:"decide",id:"review-id",allow:true}}});
  update({kind:"skills",data:{...list,available:[],installed:[{data,enabled:false}]}});
  await click("Enable");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"skills",request:{action:"enable",name:"example"}}});
  update({kind:"skills",data:{...list,available:[],installed:[{data,enabled:true}]}});
  await click("Disable");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"skills",request:{action:"disable",name:"example"}}});
});

it("keeps schedule preview, approval and running distinct, including after Chrome pairing",async()=>{
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,productivity:true});
  await click("Tools");
  const entry={id:3,version:1,target:{Reminder:"Synthetic break"},trigger:{Interval:600},last:null,last_result:"",next:null,authorized_until:null};
  const editor={entries:[entry],fixed:[],review:null,running:false};
  const automation={stopped:false,goals:0,schedules:1,workflows:0,goal_list:[],workflow_list:[],schedule_list:[],editor,inbox:[]};
  update({kind:"toolbox",data:{profiles:[],grants:[],checkpoint:null,notifications:false,memory:false,automation}});
  expect(button("Run approved schedules").disabled).toBe(true);
  await click("Review schedule");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"schedules",request:{operation:"review",key:{id:3,version:1},days:7}}}});
  const review={entry:{...entry,next:1900000000,authorized_until:1900300000},token:"opaque",actions:[]};
  update({kind:"toolbox",data:{automation:{...automation,editor:{...editor,review}}}});
  expect(document.body.textContent).toContain("Synthetic break");
  expect(document.body.textContent).toContain("Every 10 min");
  expect(button("Run approved schedules")).toBeUndefined();
  await click("Approve this schedule");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"schedules",request:{operation:"approve",token:"opaque"}}}});
  expect(JSON.stringify(localStorage)).not.toContain("opaque");
  update({kind:"toolbox",data:{automation:{...automation,editor:{...editor,entries:[review.entry]}}}});
  update({kind:"chrome",status:"connected"});
  expect(button("Approve this schedule")).toBeUndefined();
  expect(button("Run approved schedules").disabled).toBe(false);
  await click("Run approved schedules");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"schedules",request:{operation:"start"}}}});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"disconnect_chrome"}});
});

it("keeps schedule drafts gated by productivity while Chrome is connected",async()=>{
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,productivity:false});
  update({kind:"chrome",status:"connected"});
  await click("Tools");
  const editor={entries:[],fixed:[],review:null,running:false};
  const automation={stopped:false,goals:0,schedules:0,workflows:0,goal_list:[],workflow_list:[],schedule_list:[],editor,inbox:[]};
  update({kind:"toolbox",data:{profiles:[],grants:[],checkpoint:null,notifications:false,memory:false,automation}});
  expect(button("New schedule")).toBeUndefined();
  expect(document.body.textContent).toContain("Launch with productivity enabled");
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,productivity:true});
  await click("New schedule");
  expect(button("Save disabled")).toBeDefined();
  expect(document.body.textContent).not.toContain("Disconnect Chrome to manage local schedules");
});

it("edits a schedule only as a disabled draft of the displayed revision",async()=>{
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,productivity:true});
  await click("Tools");
  const entry={id:4,version:3,target:{Reminder:"Synthetic break"},trigger:{Interval:600},last:null,last_result:"",next:null,authorized_until:null};
  const editor={entries:[entry],fixed:[],review:null,running:false};
  const automation={stopped:false,goals:0,schedules:1,workflows:0,goal_list:[],workflow_list:[],schedule_list:[],editor,inbox:[]};
  update({kind:"toolbox",data:{profiles:[],grants:[],checkpoint:null,notifications:false,memory:false,automation}});
  await click("Edit");
  await click("Save disabled");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"schedules",request:{operation:"save",edit:{id:4,version:3},what:{kind:"reminder",message:"Synthetic break"},when:{kind:"interval",minutes:10}}}}});
});

it("browses memory only on request and never sends an arbitrary command", async () => {
  await click("Tools");
  update({kind:"toolbox",data:{profiles:[],grants:[],checkpoint:null,memory:true,notifications:false,automation:null}});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"memory",page:0,search:""}}});
  await click("Show memories");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"memory",page:0,search:""}}});
  update({kind:"toolbox",data:{memory_text:"Example memory"}});
  expect(document.querySelector(".tool-page")?.textContent).toContain("Example memory");
  await click("Home");
  expect(document.body.textContent).not.toContain("Example memory");
});

it("keeps checkpoint deletion behind a local confirmation", async () => {
  await click("Tools");
  update({kind:"toolbox", data:{profiles:[],grants:[],checkpoint:{id:"0123456789abcdef",state:"completed",verified_steps:2,total_steps:2},memory:false,notifications:false,automation:null}});
  await click("Discard checkpoint");
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"discard",id:"0123456789abcdef"}}});
  await click("Confirm discard");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"discard",id:"0123456789abcdef"}}});
});

it("keeps Files gated and opens the narrow navigation menu", async () => {
  update({ kind: "ready", model: "test", effort: "medium", details: false, folders: false });
  expect(button("Files").disabled).toBe(true);
  await click("Open navigation");
  const menu = document.querySelector<HTMLDialogElement>(".sidebar-dialog")!;
  expect(menu.open).toBe(true);
  expect(menu.querySelector<HTMLButtonElement>('[aria-label="Files"]')?.disabled).toBe(true);
  await act(async () => menu.querySelector<HTMLButtonElement>('[aria-label="Settings"]')!.click());
  expect(button("Experimental Effects")).toBeTruthy();
  expect(button("Open navigation").getAttribute("aria-expanded")).toBe("false");
});
it("starts Google consent locally and refreshes Calendar without restarting", async () => {
  const calendar = { message: "Google is signed out.", action: "Connect Google" };
  update({ kind: "ready", model: "test", effort: "medium", details: false, folders: false, calendar });
  await click("Settings");
  await click("Connect Google");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "connect_google" } });
  update({ kind: "calendar", calendar, connecting: true, error: null });
  expect(button("Connect Google")).toBeUndefined();
  update({ kind: "google_waiting", seconds: 300 });
  expect(document.querySelector("[role=timer]")?.textContent).toBe("5:00");
  await click("Cancel sign-in");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "cancel_google" } });
  update({ kind: "calendar", calendar, connecting: false, error: "Sign-in cancelled." });
  expect(document.querySelector("[role=timer]")).toBeNull();
  expect(document.querySelector(".calendar-access [role=alert]")?.textContent).toBe("Sign-in cancelled.");
  await click("Connect Google");
  update({ kind: "calendar", calendar, connecting: true, error: null });
  update({ kind: "calendar", calendar: { message: "Calendar write consent is on file.", action: null }, connecting: false, error: null });
  expect(button("Connect Google")).toBeUndefined();
  expect(document.querySelector(".calendar-access [role=status]")?.textContent).toContain("write consent");
  expect(document.querySelector(".calendar-access [role=alert]")).toBeNull();
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", { input: { kind: "ask" } });
});
it("shows Calendar setup and confirms a literal Google preview by its exact ID", async () => {
  update({
    kind: "ready",
    model: "test",
    effort: "medium",
    details: false,
    folders: false,
    calendar: { message: "Sign in to allow event changes.", action: "Connect Google" },
  });
  await click("Settings");
  expect(document.body.textContent).toContain("Sign in to allow event changes.");
  const preview =
    "EXTERNAL ACTION calendar_create_event\nTitle: <b>Reminder</b>\nTime zone: Asia/Dubai";
  update({
    kind: "google_approval",
    id: "action",
    preview,
    seconds: 120,
    write: true,
  });
  const dialog = document.querySelector("dialog")!;
  const heading = document.getElementById(
    dialog.getAttribute("aria-labelledby")!,
  );
  expect(heading?.textContent).toContain("Confirm exact");
  const review = dialog.querySelector("code")!;
  expect(review.tabIndex).toBe(0);
  expect(review.textContent).toBe(preview);
  expect(document.querySelector("dialog code b")).toBeNull();
  await click("Approve once");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "decide", id: "action", allow: true },
  });
});
it("shows desktop control availability only from Rust and retains a single takeover receipt", async () => {
  await click("Settings");
  update({ kind: "desktop_status", state: "disabled", message: "Disabled at launch" });
  expect(document.body.textContent).toContain("Disabled at launch");
  update({ kind: "desktop_status", state: "blocked", message: "Disconnect Chrome first" });
  expect(document.body.textContent).toContain("Disconnect Chrome first");
  update({ kind: "desktop_status", state: "available", message: "Request access" });
  expect(document.body.textContent).toContain("Request access");
  await click("Home");
  const running = { kind: "desktop_status", state: "executing", message: "Calculator" } as const;
  update(running);
  update(running);
  expect(button("Floating orb").disabled).toBe(true);
  expect(document.body.textContent).toContain("Press any key to stop");
  await click("Exit");
  await click("Stop desktop control");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "cancel" } });
  await click("Stay");
  const paused = { kind: "desktop_status", state: "paused", message: "Verified expansion. Selection pending." } as const;
  update(paused);
  update(paused);
  update({ kind: "busy", active: false });
  await click("Tasks");
  expect(button("Stop desktop control")).toBeUndefined();
  expect(document.body.textContent).toContain("Paused — you took control");
  expect(document.body.textContent?.split(paused.message)).toHaveLength(2);
  update({ kind: "profile_changed" });
  expect(document.body.textContent).not.toContain(paused.message);
});

it("confirms desktop control once on Enter release and ignores stale or repeated approval input", async () => {
  const request = {
    kind: "desktop_approval", id: "bound-ui", seconds: 30, action: true,
    preview: "Notepad · input\nSet text to <b>literal</b>",
  } as const;
  update({ kind: "desktop_status", state: "awaiting", message: "Review the action" });
  update(request);
  const dialog = document.querySelector("dialog")!;
  expect(dialog.querySelector("code")?.textContent).toBe(request.preview);
  expect(dialog.querySelector("code b")).toBeNull();
  expect(dialog.querySelector(".review-line")?.textContent).toContain("Desktop control");
  const approve = button("Approve once");
  const enter = (type: string, repeat = false) =>
    act(() => { approve.dispatchEvent(new KeyboardEvent(type, { key: "Enter", repeat, bubbles: true, cancelable: true })); });
  mock.invoke.mockClear();
  enter("keydown", true);
  enter("keyup");
  enter("keydown");
  enter("keydown", true);
  expect(mock.invoke).not.toHaveBeenCalled();
  enter("keyup");
  act(() => approve.click());
  update(request);
  expect(document.querySelector("dialog")).toBeNull();
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: request.id, allow: true } });
  expect(mock.invoke.mock.calls.filter(args => (args as unknown[])[0] === "dispatch")).toHaveLength(1);
  expect(JSON.stringify(localStorage)).not.toContain("literal");
});

it("separates desktop control capture, transmission and exact clicks from paired Chrome", async () => {
  const read = { kind: "desktop_approval", action: false, seconds: 10 } as const;
  update({ kind: "desktop_status", state: "awaiting", message: "Local access" });
  update({ ...read, id: "capture", preview: "Capture this Calculator window locally" });
  const approve = button("Approve once");
  act(() => { approve.dispatchEvent(new MouseEvent("mousedown", { bubbles: true })); });
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: "capture", allow: true } });
  await click("Approve once");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: "capture", allow: true } });
  update({ kind: "dismiss" });
  update({ kind: "desktop_status", state: "awaiting", message: "Provider transmission" });
  update({ ...read, id: "transmit", preview: "Send pixels to the selected provider" });
  expect(document.querySelector("dialog")?.textContent).toContain("Send pixels");
  await click("Deny");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: "transmit", allow: false } });
  update({ kind: "desktop_status", state: "awaiting", message: "Exact operation" });
  update({ ...read, id: "action", action: true, preview: "Clear Calculator" });
  const stale = button("Approve once");
  update({ kind: "chrome", status: "connected" });
  update({ kind: "desktop_status", state: "blocked", message: "Disconnect Chrome first" });
  act(() => stale.click());
  expect(document.querySelector("dialog")).toBeNull();
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: "action", allow: true } });
  await click("Settings");
  expect(document.querySelector("#desktop-control")?.textContent).toContain("Disconnect Chrome first");
});
it("keeps window action approval exact while Chrome is connected",async()=>{
  update({kind:"chrome",status:"connected"});
  update({kind:"desktop_status",state:"awaiting",message:"Check action"});
  update({kind:"desktop_approval",id:"win",seconds:30,action:true,preview:"Clear Calculator"});
  expect(document.querySelector("dialog")?.textContent).toContain("Clear Calculator");
  expect(document.querySelector("dialog")?.textContent).not.toContain("Approve for session");
  await click("Approve once");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"win",allow:true}});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"disconnect_chrome"}});
});

it("dismisses desktop control reads on expiry and invalidates pending keyboard confirmation", () => {
  vi.useFakeTimers();
  try {
    update({ kind: "desktop_status", state: "awaiting", message: "Review" });
    update({ kind: "desktop_approval", id: "read", seconds: 1, action: false, preview: "Inspect Calculator" });
    const approve = button("Approve once");
    act(() => { approve.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
    act(() => vi.advanceTimersByTime(1100));
    act(() => { approve.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", bubbles: true })); });
    expect(document.querySelector("dialog")).toBeNull();
    expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: "read", allow: false } });
    expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", { input: { kind: "decide", id: "read", allow: true } });
  } finally {
    vi.useRealTimers();
  }
});
it("expires a dialog once and ignores its stale approval button", () => {
  vi.useFakeTimers();
  try {
    update({ kind: "permission", id: "short", path: "fixture", seconds: 2 });
    const stale = button("Approve once");
    act(() => vi.advanceTimersByTime(3000));
    act(() => stale.click());
    expect(document.querySelector("dialog")).toBeNull();
    expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
      input: { kind: "decide", id: "short", allow: false },
    });
    expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", {
      input: { kind: "decide", id: "short", allow: true },
    });
  } finally {
    vi.useRealTimers();
  }
});
it("uses reported voice phases and sends stop through the bridge", async () => {
  await click("Start voice");
  update({ kind: "voice", state: "listening" });
  expect(document.querySelector(".orb.listening")).toBeTruthy();
  await click("Finish");
  update({ kind: "voice", state: "speaking" });
  expect(document.querySelector(".orb.speaking")).toBeTruthy();
  await click("Interrupt");
  await click("Stop voice");
  for (const kind of ["voice", "talk", "interrupt", "stop_voice"]) {
    expect(mock.invoke).toHaveBeenCalledWith("dispatch", { input: { kind } });
  }
  update({ kind: "voice", state: "off" });
  expect(button("Start voice")).toBeTruthy();
});
it("withdraws the current prompt on close without accepting a replaced prompt", () => {
  update({ kind: "permission", id: "old", path: "first", seconds: 30 });
  update({ kind: "permission", id: "current", path: "second", seconds: 30 });
  act(() => mock.hooks.get("closing")!({ payload: { kind: "dismiss" } }));
  expect(document.querySelector("dialog")).toBeNull();
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "decide", id: "current", allow: false },
  });
  expect(button("Quit")).toBeTruthy();
});
it("opens and reopens the Quick Ask diagram without a second model request", async () => {
  update({kind:"quick_sent",text:"Draw the water cycle"});
  update({kind:"diagram",diagram:sampleDiagram});
  update({kind:"answer",text:"Water cycle",usage:""});
  expect(mock.invoke).toHaveBeenCalledWith("show_diagram", {diagram:sampleDiagram});
  mock.invoke.mockClear();
  await click("Reopen diagram");
  expect(mock.invoke).toHaveBeenCalledWith("show_diagram", {diagram:sampleDiagram});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",expect.anything());
  expect(JSON.stringify(localStorage)).not.toContain(sampleDiagram.title);
  await click("Settings");
  await click("Preview visual explanation");
  expect(mock.invoke).toHaveBeenCalledWith("show_diagram", {diagram:sampleDiagram});
});

it("draws closed cycles and open flows, treats labels as text and respects reduced motion", async () => {
  localStorage.setItem("display.liquid-glass", '{"theme":2,"reduced":true}');
  const cycle = {...sampleDiagram, layout: "cycle" as const, steps:sampleDiagram.steps.map(({label,caption}) => ({label,caption}))};
  await act(async () => root.render(<Illustration diagram={cycle}/>));
  expect(document.querySelector(".diagram")?.getAttribute("data-theme")).toBe("2");
  expect(document.querySelectorAll(".diagram-field g")).toHaveLength(4);
  expect(button("Play")).toBeDefined();
  await click("Next step");
  expect(document.querySelector(".diagram-notes strong")?.textContent).toBe("Condensation");
  const steps = [{label:"<img src=x>",caption:"<script>bad()</script>"}, sampleDiagram.steps[1]];
  await act(async () => root.render(<Illustration key="flow" diagram={{title:"Test",layout:"flow",steps}}/>));
  expect(document.querySelectorAll(".diagram-field g")).toHaveLength(1);
  expect(document.querySelector(".diagram :is(img,script)")).toBeNull();
  expect(document.querySelector(".diagram-notes p")?.textContent).toBe(steps[0].caption);
});

it("traces the subject in layers, pauses and replays without drawing future stages", async () => {
  await act(async () => root.render(<Illustration diagram={sampleDiagram}/>));
  const count = () => document.querySelectorAll(".pen-line").length;
  const initial = count();
  expect(initial).toBeGreaterThan(10);
  expect(document.querySelector(".diagram-field button")).toBeNull();
  expect(document.querySelector(".tracing .pen-tip")).not.toBeNull();
  await click("Pause");
  expect(document.querySelector(".sketch")?.getAttribute("data-paused")).toBe("true");
  await click("Precipitation");
  expect(count()).toBeGreaterThan(initial);
  expect(document.querySelector(".sketch")?.textContent).toContain("Rain");
  expect(document.querySelector(".sketch")?.textContent).not.toContain("Runoff");
  await click("Collection");
  expect(document.querySelector(".sketch")?.textContent).toContain("Runoff");
  await click("Replay");
  expect(count()).toBe(initial);
  expect(document.querySelector(".tracing")).not.toBeNull();
});

it("shows complete ink without autoplay under reduced motion", async () => {
  localStorage.setItem("display.liquid-glass", '{"reduced":true}');
  await act(async () => root.render(<Illustration diagram={sampleDiagram}/>));
  expect(document.querySelector(".tracing")).toBeNull();
  expect(document.querySelector(".pen-line")).not.toBeNull();
  await click("Next step");
  expect(document.querySelector(".tracing")).toBeNull();
  expect(document.querySelector(".sketch")?.textContent).toContain("Wind");
});

it("stops automatic progression on manual selection and clears pending timers", async () => {
  await act(async () => root.render(null));
  vi.useFakeTimers();
  try {
    await act(async () => root.render(<Illustration diagram={sampleDiagram}/>));
    act(() => { vi.advanceTimersByTime(12000); });
    expect(document.querySelector(".diagram-notes strong")?.textContent).toBe("Condensation");
    await click("Previous step");
    act(() => { vi.advanceTimersByTime(12000); });
    expect(document.querySelector(".diagram-notes strong")?.textContent).toBe("Evaporation");
    await click("Play");
    await act(async () => root.render(null));
    expect(vi.getTimerCount()).toBe(0);
  } finally { vi.useRealTimers(); }
});

it("draws the explanation frame and confines title-bar commands to the presentation window",async()=>{
  await act(async()=>root.render(<Illustration diagram={sampleDiagram}/>));
  expect(document.querySelectorAll(".edge-trace")).toHaveLength(2);
  const title=document.querySelector(".diagram-drag")!;
  mock.invoke.mockClear();
  for(const detail of [1,2]){
    act(()=>{title.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,detail}));});
  }
  await click("Minimize explanation");
  await click("Maximize or restore explanation");
  await click("Close explanation");
  expect(mock.invoke.mock.calls).toEqual(["drag","maximize","minimize","maximize","close"].map(action=>["diagram_control",{action}]));
});

it("keeps the frame still with motion disabled and preserves the chosen theme",async()=>{
  localStorage.setItem("display.liquid-glass", '{"theme":1,"reduced":true}');
  await lesson("model");
  expect(document.querySelector(".drawing-frame")?.getAttribute("data-theme")).toBe("1");
  expect(document.querySelector(".glass-rim")).toBeTruthy();
  expect(document.querySelector(".edge-trace")).toBeNull();
  expect(button("Close explanation")).toBeTruthy();
});

async function lesson(layout: string) {
  const diagram = (lessons as Diagram[]).find(d=>d.layout===layout)!;
  await act(async()=>root.render(<Illustration diagram={diagram}/>));
}

it("draws a shaded 3D structure with a pausable camera and successive bonds", async()=>{
  localStorage.setItem("display.liquid-glass", '{"reduced":true}');
  await lesson("model");
  expect(button("Rotate")).toBeTruthy();
  expect(document.querySelectorAll(".solid-model circle")).toHaveLength(1);
  await click("Next");
  expect(document.querySelectorAll(".solid-model line")).toHaveLength(4);
  await click("Next");
  expect(document.querySelectorAll(".solid-model circle")).toHaveLength(5);
});

it("pairs a typeset equation with its geometric construction",async()=>{
  await lesson("math");
  expect(document.querySelectorAll(".equation sup")).toHaveLength(3);
  await click("Next");
  expect(document.querySelector(".equation")?.textContent).toContain("25");
  expect(document.querySelectorAll(".pen-line").length).toBeGreaterThan(2);
});

it("requires the highlighted click at every tutorial stage",async()=>{
  await lesson("guide");
  expect(button("Next")).toBeUndefined();
  await click("Select Light source");
  await click("Select Mirror");
  expect(document.body.textContent).not.toContain("Tutorial complete");
  await click("Select Reflection");
  expect(document.body.textContent).toContain("Tutorial complete");
  await click("Restart");
  expect(button("Select Light source")).toBeTruthy();
});

it("scores a quiz once per question and reveals feedback only after selection",async()=>{
  await lesson("quiz");
  expect(button("Next").disabled).toBe(true);
  expect(document.querySelector("[data-answer=right]")).toBeNull();
  await click("8 seconds");
  expect(button("About 8 minutes").disabled).toBe(true);
  expect(document.body.textContent).toContain("0 / 3 correct");
  await click("Next");
  await click("Gravity");
  expect(document.body.textContent).toContain("1 / 3 correct");
});

it("switches mind map branches without an inference",async()=>{
  await lesson("mindmap");
  mock.invoke.mockClear();
  await click("Chemical");
  expect(document.querySelector(".leaves")?.textContent).toContain("Fuel");
  expect(mock.invoke).not.toHaveBeenCalled();
});

it("opens desktop ink only from the local control and sends nothing on crop cancellation",async()=>{
  mock.invoke.mockClear();
  mockImageRead();
  await click("Draw over desktop");
  expect(mock.invoke).toHaveBeenCalledWith("open_ink");
  await act(async()=>transfer(document.querySelector("main")!,"drop",[imageFile("fixture.png")]));
  await click("Circle & Ask");
  expect(button("Use circled area").disabled).toBe(true);
  await act(async()=>document.querySelector<HTMLButtonElement>(".circle-ask button")!.click());
  expect(document.querySelector(".attachment-preview img")?.getAttribute("alt")).toBe("fixture.png");
  expect(mock.invoke).toHaveBeenCalledTimes(1);
});

function update(e: Update) {
  act(() => mock.hooks.get("assistant")!({ payload: e }));
}
function button(label: string) {
  return [...document.querySelectorAll("button")].find(
    (b) => b.textContent === label || b.ariaLabel === label,
  )!;
}
async function click(label: string) {
  await act(async () => button(label).click());
}
beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  Object.assign(window, { matchMedia: () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }) });
  Object.assign(HTMLDialogElement.prototype, {
    showModal(this: HTMLDialogElement) {
      this.open = true;
    },
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  localStorage.clear();
  mock.invoke.mockClear();
  document.body.innerHTML = '<div id="root"></div>';
  root = createRoot(document.getElementById("root")!);
  await act(async () => root.render(<App />));
  update({
    kind: "ready",
    model: "test",
    effort: "medium",
    details: true,
    folders: true,
  });
});
afterEach(() => {
  act(() => root.unmount());
  vi.restoreAllMocks();
});
it("groups all 14 local examples and keeps shortcut editing out of Home",async()=>{
  await click("Settings");
  const library=document.querySelector(".lesson-library")!;
  expect(library.querySelectorAll("details")).toHaveLength(3);
  expect(library.querySelectorAll("button")).toHaveLength(14);
  expect(document.querySelector(".quick-settings kbd")?.textContent).toBe("Ctrl");
  expect(button("Apply shortcut")).toBeUndefined();
  await act(async()=>library.querySelectorAll("summary")[2].click());
  await click("A quick space quiz");
  expect(mock.invoke).toHaveBeenCalledWith("show_diagram",{diagram:lessons.find(lesson=>lesson.layout==="quiz")});
  await click("Home");
  expect(document.querySelector(".desktop-settings")).toBeNull();
  expect(document.querySelector(".command-rim")).toBeTruthy();
});

it("keeps Liquid Glass active and ignores the legacy toggle without losing other preferences", async () => {
  localStorage.setItem("display", '{"theme":2}');
  localStorage.setItem("display.liquid-glass", '{"liquidGlass":false,"theme":1,"reduced":true}');
  act(() => root.unmount());
  root = createRoot(document.getElementById("root")!);
  await act(async () => root.render(<App />));
  expect(document.querySelector("main")?.dataset.liquid).toBe("true");
  expect(document.querySelector(".command-rim")?.getAttribute("aria-hidden")).toBe("true");
  expect(document.querySelector('[aria-label="Quick actions"]')?.textContent)
    .toBe("Analyze systemWork with filesRecent tasks");
  await click("Settings");
  expect([...document.querySelectorAll("label")].some(label => label.textContent?.trim() === "Liquid Glass")).toBe(false);
  const saved = JSON.parse(localStorage["display.liquid-glass"]);
  expect(saved).toMatchObject({theme:1,reduced:true});
  expect(saved).not.toHaveProperty("liquidGlass");
  expect(localStorage.getItem("display")).toBe('{"theme":2}');
});

it("changes only the colored highlight at the end of a tint cycle", () => {
  const highlight = document.querySelector<HTMLElement>(".command-rim .tinted")!;
  const iterate = (animationName: string) => {
    const event = Object.assign(new Event("animationiteration", { bubbles: true }), { animationName });
    highlight.dispatchEvent(event);
  };
  vi.spyOn(Math, "random").mockReturnValue(0.75);
  iterate("command-shimmer");
  expect(highlight.style.getPropertyValue("--rim-hue")).toBe("");
  iterate("command-tint");
  expect(highlight.style.getPropertyValue("--rim-hue")).toBe("75deg");
  expect(document.querySelectorAll(".command-rim [style]")).toHaveLength(1);
});

it("keeps the cobalt orb in floating mode and restores the particle option", async () => {
  expect(document.querySelector(".glass-orb")).toBeTruthy();
  await click("Floating orb");
  expect(document.querySelector(".mini .glass-orb")).toBeTruthy();
  await click("Expand workspace");
  await click("Settings");
  const style = document.querySelector<HTMLSelectElement>('option[value="glass"]')!.parentElement as HTMLSelectElement;
  act(() => {
    style.value = "particles";
    style.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(document.querySelector(".glass-orb")).toBeNull();
  expect(document.body.textContent).toContain("Particle density");
  expect(JSON.parse(localStorage["display.liquid-glass"]).particles).toBe(true);
});
it("switches pages, theme, motion and floating layout with fallback rendering", async () => {
  expect(document.querySelector("canvas")?.dataset.fallback).toBe("true");
  await click("Settings");
  await click("Blue / Tangerine");
  expect(document.querySelector("main")?.dataset.theme).toBe("1");
  act(() =>
    [...document.querySelectorAll("label")].find(label => label.textContent?.trim() === "Reduce motion")!.querySelector("input")!.click(),
  );
  expect(JSON.parse(localStorage["display.liquid-glass"]).reduced).toBe(true);
  await click("Home");
  await click("Floating orb");
  await click("Expand workspace");
  expect(mock.invoke).toHaveBeenCalledWith(
    "layout",
    expect.objectContaining({ mode: "expand" }),
  );
});
it("defaults to the ASCII reveal and isolates previews from Home", async () => {
  expect(document.querySelector(".experimental-background")?.parentElement).toBe(
    document.querySelector(".body"),
  );
  expect(document.querySelector(".experimental-background")?.getAttribute("data-effect")).toBe("ascii");
  await click("Settings");
  await click("Experimental Effects");
  expect(document.querySelectorAll(".experimental-preview")).toHaveLength(2);
  expect(document.querySelectorAll(".experimental-canvas")).toHaveLength(0);
  const toggles = document.querySelectorAll<HTMLInputElement>(
    ".experimental-card input",
  );
  act(() => toggles[0].click());
  expect(
    document.querySelectorAll(".experimental-canvas[data-fallback]"),
  ).toHaveLength(1);
  act(() => toggles[1].click());
  expect(document.querySelectorAll(".experimental-canvas")).toHaveLength(2);
  const palette = document.querySelector<HTMLSelectElement>(
    ".experimental-effects select",
  )!;
  act(() => {
    palette.value = "2";
    palette.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(
    document.querySelector(".experimental-effects")?.getAttribute("data-theme"),
  ).toBe("2");
  expect(document.querySelector("main")?.dataset.theme).toBe("0");
  act(() =>
    document
      .querySelectorAll<HTMLInputElement>(".experimental-card input")[1]
      .click(),
  );
  expect(document.querySelectorAll(".experimental-canvas")).toHaveLength(1);
  await click("Home");
  expect(document.querySelector(".experimental-background")?.getAttribute("data-effect")).toBe("ascii");
  expect(document.querySelector(".orb")).not.toBeNull();
  await click("Settings");
  await click("Experimental Effects");
  expect(document.querySelectorAll(".experimental-canvas")).toHaveLength(0);
});
it("shows only the selected opt-in background and switches it off from Settings", async () => {
  await click("Settings");
  await click("Experimental Effects");
  function chooseBackground(value: string) {
    const select = [...document.querySelectorAll("label")]
      .find((label) => label.textContent?.startsWith("App background"))
      ?.querySelector("select")!;
    act(() => {
      select.value = value;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }
  chooseBackground("waves");
  expect(document.querySelector(".experimental-background")).toBeNull();
  await click("Home");
  expect(
    document
      .querySelector(".experimental-background")
      ?.getAttribute("data-effect"),
  ).toBe("waves");
  expect(document.querySelector(".orb")).not.toBeNull();
  expect(JSON.parse(localStorage["display.liquid-glass"]).appBackground).toBe("waves");
  await click("Settings");
  await click("Experimental Effects");
  chooseBackground("rings");
  await click("Home");
  expect(document.querySelectorAll(".experimental-background")).toHaveLength(1);
  expect(
    document
      .querySelector(".experimental-background")
      ?.getAttribute("data-effect"),
  ).toBe("rings");
  await click("Settings");
  await click("Experimental Effects");
  chooseBackground("off");
  await click("Home");
  expect(document.querySelector(".experimental-background")).toBeNull();
});
it("submits and replaces provisional output with the completed answer", async () => {
  const input = document.querySelector<HTMLInputElement>(
    "[aria-label=Command]",
  )!;
  act(() => {
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )!.set!.call(input, "hello");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click("Send");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "ask", text: "hello" },
  });
  update({ kind: "delta", text: "provisional" });
  expect(document.body.textContent).toContain("provisional");
  update({ kind: "answer", text: "finished", usage: "mock" });
  expect(document.body.textContent).not.toContain("provisional");
  expect(document.body.textContent).toContain("finished");
});
it("keeps user text literal and unknown code languages readable", async () => {
  const input = document.querySelector<HTMLInputElement>(
    "[aria-label=Command]",
  )!;
  act(() => {
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )!.set!.call(input, "**literal**");
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click("Send");
  update({ kind: "answer", text: "```unknown\n<a>\n```", usage: "" });
  expect(document.querySelector(".message p")?.textContent).toBe("**literal**");
  expect(document.querySelector("pre code")?.textContent).toBe("<a>");
  expect(document.querySelector("pre a")).toBeNull();
});
it("renders assistant Markdown and wraps wide GFM tables", async () => {
  await click("Tasks");
  update({
    kind: "answer",
    usage: "",
    text: "## Report\n\n**Ready** and *verified*\n\n- one\n- two\n\n> Notes\n\n| Drive | Size |\n| --- | ---: |\n| C | 115 |",
  });
  const reply = document.querySelector(".message")!;
  expect(reply.querySelector("h2")?.textContent).toBe("Report");
  expect(reply.querySelector("strong")?.textContent).toBe("Ready");
  expect(reply.querySelector("em")?.textContent).toBe("verified");
  expect(reply.querySelectorAll("li")).toHaveLength(2);
  expect(reply.querySelector("blockquote p")?.textContent).toBe("Notes");
  expect(
    reply.querySelector(".table-scroll table td:last-child")?.textContent,
  ).toBe("115");
});
it("streams incomplete syntax and copies the final highlighted source", async () => {
  await click("Tasks");
  update({ kind: "delta", text: "**Draft" });
  update({ kind: "delta", text: "**\n\n```rust\nlet x" });
  expect(document.querySelector(".message strong")?.textContent).toBe("Draft");
  expect(document.querySelector("pre code")?.textContent).toContain("let x");
  const source = 'let x = "<script>";';
  update({ kind: "answer", text: "```rust\n" + source + "\n```", usage: "" });
  expect(document.querySelector("pre .keyword")?.textContent).toBe("let");
  expect(document.querySelector("script")).toBeNull();
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  await click("Copy code");
  expect(writeText).toHaveBeenCalledWith(source);
});
it("blocks raw HTML, remote images and unsafe destinations in both paths", async () => {
  await click("Tasks");
  const text =
    "<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\n![pixel](https://example.org/pixel) [safe](https://example.org/) [bad](JaVaScRiPt:alert) [data](data:text/html,abc) [file](file:///C:/x) [relative](//example.org/) [ipc](ipc://localhost)";
  for (const kind of ["delta", "answer"] as const) {
    update({ kind, text, usage: "" });
    const reply = document.querySelector(".message")!;
    expect(reply.querySelector("img,script,iframe,[onerror]")).toBeNull();
    expect(reply.querySelectorAll("a")).toHaveLength(1);
    expect(reply.querySelector("a")?.href).toBe("https://example.org/");
    expect(reply.querySelector("a")?.rel).toContain("noreferrer");
  }
});
function imageFile(name: string, type = "image/png") {
  return new File(["fixture"], name, { type });
}
it("retains oversized UTF-8 drafts without submitting or locking the composer",async()=>{
  const field=document.querySelector<HTMLInputElement>("[aria-label=Command]")!;
  const type=(text:string)=>act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,text);
    field.dispatchEvent(new Event("input",{bubbles:true}));
  });
  type("界".repeat(5462));
  await click("Send");
  expect(field.value.length).toBe(5462);
  expect(document.body.textContent).toContain("16 KiB");
  type("界".repeat(5461)+"x");
  await click("Send");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"ask",text:"界".repeat(5461)+"x"}});
  expect(mock.invoke.mock.calls.filter(call=>JSON.stringify(call).includes('"ask"'))).toHaveLength(1);
});

it.each([true,false])("discards an image read completed under a different profile, timetable=%s",async timetable=>{
  let complete!:()=>void;
  vi.spyOn(FileReader.prototype,"readAsDataURL").mockImplementation(function(this:FileReader){
    complete=()=>{
      Object.defineProperty(this,"result",{value:"data:image/png;base64,Zml4dHVyZQ=="});
      this.onload?.call(this,new ProgressEvent("load") as ProgressEvent<FileReader>);
    };
  });
  const target=timetable?button("Drop timetable"):document.querySelector("[aria-label=Command]")!;
  await act(async()=>transfer(target,"drop",[imageFile("private.png")]));
  update({kind:"profile_changed"});
  await act(async()=>complete());
  expect(mock.invoke.mock.calls.some(call=>JSON.stringify(call).includes("Zml4dHVyZQ"))).toBe(false);
  expect(document.querySelector(".attachment-preview")).toBeNull();
});

it("keeps surviving message nodes and preserves identical replies when history rolls over",()=>{
  for(let i=0;i<12;i++){
    update({kind:"quick_sent",text:"Question"});
    update({kind:"answer",text:"**Same answer**",usage:"mock"});
  }
  const reply=document.querySelectorAll(".message")[1];
  expect(reply.querySelector("strong")?.textContent).toBe("Same answer");
  update({kind:"quick_sent",text:"Another"});
  const retained=document.querySelectorAll(".message")[0]===reply;
  update({kind:"answer",text:"**Same answer**",usage:"mock"});
  expect(document.querySelectorAll(".message strong")).toHaveLength(12);
  expect(retained).toBe(true);
});

function mockImageRead() {
  return vi
    .spyOn(FileReader.prototype, "readAsDataURL")
    .mockImplementation(function (this: FileReader, file) {
      Object.defineProperty(this, "result", {
        value: `data:${file.type};base64,Zml4dHVyZQ==`,
      });
      this.onload?.call(
        this,
        new ProgressEvent("load") as ProgressEvent<FileReader>,
      );
    });
}
it("sends a timetable only from its own target and invalidates a checked preview on edit", async () => {
  mockImageRead();
  const drop = button("Drop timetable");
  await act(async () => transfer(drop, "drop", [imageFile("lab.png")]));
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {input: {kind: "timetable",
    request: {action: "analyze", image: "Zml4dHVyZQ=="}}});
  expect(document.querySelector(".attachment-draft")).toBeNull();
  const classes = [{subject:"Physics Lab",day:2,start:"09:00",end:"11:00",room:"204",
    week:"every",uncertain:false,exclusions:[],reminder:null}];
  update({kind:"timetable",data:{stage:"classes",classes}});
  update({kind:"timetable",data:{stage:"preview",preview:{count:4,rows:[
    {first:"2027-01-05",last:"2027-01-26",count:4,reminder_at:"08:30"}
  ]}}});
  expect(document.body.textContent).toContain("08:30");
  update({kind:"timetable",data:{stage:"report",save:false,report:{
    account:"fixture",planned:0,occurrences:0,preview:"",created:[],failed:[],uncertain:[],revisions:[],
    skipped:["Lab"],row_findings:["Overlaps an existing event"]
  }}});
  expect(document.querySelector(".class-finding")?.textContent).toContain("Overlaps an existing event");
  const subject = document.querySelector<HTMLInputElement>('[aria-label="Subject 1"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(subject, "Chemistry");
    subject.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(document.body.textContent).not.toContain("08:30");
  expect(button("Review & save").disabled).toBe(true);
  update({kind:"busy",active:false});
  await click("Discard timetable");
  expect(document.querySelector(".timetable img")).toBeNull();
  expect(JSON.stringify(localStorage)).not.toContain("Zml4dHVyZQ==");
});

it("allows Google connection and scoped calendar reads without dropping Chrome",async()=>{
  const ready={kind:"ready",model:"test",effort:"medium",details:true,folders:true} as const;
  update({...ready,calendar:{message:"Google signed out.",action:"Connect Google"}});
  update({kind:"chrome",status:"reconnecting"});
  await click("Settings");
  expect(button("Connect Google").disabled).toBe(true);
  update({kind:"chrome",status:"connected"});
  await click("Connect Google");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"connect_google"}});
  update({kind:"calendar",calendar:{message:"Google connected",action:null,reads:true,writes:true},connecting:false,error:null});
  update({kind:"busy",active:false});
  await click("Allow Calendar reads this session");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"calendar_reads",session:true}});
  expect(button("Disconnect Chrome")).toBeDefined();
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"disconnect_chrome"}});
});

it("offers separate Gmail compose consent without disconnecting Chrome or enabling Calendar writes", async()=>{
  const ready={kind:"ready",model:"test",effort:"medium",details:true,folders:true} as const;
  const calendar={message:"Read access",action:"Enable Calendar writes",reads:true,writes:false,gmail_writes:false,can_enable_gmail:true};
  update({...ready,calendar});
  update({kind:"chrome",status:"reconnecting"});
  await click("Settings");
  expect(button("Enable Gmail drafts and sending").disabled).toBe(true);
  update({kind:"chrome",status:"connected"});
  await click("Enable Gmail drafts and sending");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"enable_gmail"}});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"disconnect_chrome"}});
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"connect_google"}});
  update({kind:"calendar",calendar:{...calendar,can_enable_gmail:false,gmail_writes:true},connecting:false,error:null});
  expect(document.body.textContent).toContain("Gmail drafts and sending are enabled");
  expect(button("Enable Calendar writes")).toBeDefined();
  expect(document.body.textContent).not.toContain("Gmail pause");
});

it("allows timetable checks while paired without queuing a Calendar save on disconnect", async () => {
  mockImageRead();
  localStorage.setItem("timetable.preferences.v1",JSON.stringify({
    calendar:"primary",start:"2027-01-04",end:"2027-01-31",zone:"Asia/Dubai",
    pattern:"weekly",anchor:"",reminder:"30",auto:true
  }));
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,calendar:{message:"Connected",action:null,reads:true,writes:true}});
  update({kind:"chrome",status:"reconnecting"});
  expect(button("Drop timetable").disabled).toBe(true);
  update({kind:"chrome",status:"connected"});
  await act(async () => transfer(button("Drop timetable"),"drop",[imageFile("lab.png")]));
  update({kind:"timetable",data:{stage:"classes",classes:[{
    subject:"Physics Lab",day:2,start:"09:00",end:"11:00",room:"204",
    week:"every",uncertain:false,exclusions:[],reminder:null
  }]}});
  update({kind:"busy",active:false});
  update({kind:"timetable",data:{stage:"preview",preview:{count:4,rows:[
    {first:"2027-01-05",last:"2027-01-26",count:4,reminder_at:"08:30"}
  ]}}});
  update({kind:"busy",active:false});
  expect(document.body.textContent).toContain("08:30");
  expect(button("Check Calendar").disabled).toBe(false);
  expect(button("Review & save").disabled).toBe(false);
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", {input: {kind:"timetable",
    request:expect.objectContaining({action:"calendar"})}});
  await click("Check Calendar");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {input: {kind:"timetable",
    request:expect.objectContaining({action:"calendar",save:false})}});
  mock.invoke.mockClear();
  update({kind:"busy",active:false});
  update({kind:"chrome",status:"disconnected"});
  expect(button("Review & save").disabled).toBe(false);
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch", {input: {kind:"timetable",
    request:expect.objectContaining({action:"calendar"})}});
});

it("opens one batch review only for a clear drop with explicit saved preferences", async () => {
  mockImageRead();
  localStorage.setItem("timetable.preferences.v1",JSON.stringify({
    calendar:"primary",start:"2027-01-04",end:"2027-01-31",zone:"Asia/Dubai",
    pattern:"weekly",anchor:"",reminder:"30",auto:true
  }));
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,calendar:{message:"Connected",action:null,reads:true,writes:true}});
  await act(async () => transfer(button("Drop timetable"),"drop",[imageFile("lab.png")]));
  const row = {subject:"Physics Lab",day:2,start:"09:00",end:"11:00",room:"204",
    week:"every",uncertain:false,exclusions:[],reminder:null};
  update({kind:"timetable",data:{stage:"classes",classes:[row]}});
  update({kind:"busy",active:false});
  const actions = () => (mock.invoke.mock.calls as unknown as [string, {input?:{request?:{action:string}}}][])
    .map(([,args])=>args?.input?.request?.action).filter(Boolean);
  expect(actions()).toEqual(["analyze","preview"]);
  update({kind:"timetable",data:{stage:"preview",preview:{count:4,rows:[
    {first:"2027-01-05",last:"2027-01-26",count:4,reminder_at:"08:30"}
  ]}}});
  update({kind:"busy",active:false});
  expect(actions()).toEqual(["analyze","preview","calendar"]);
  update({kind:"google_approval",id:"batch",preview:"Timetable · fixture\nPhysics Lab",write:true,seconds:60});
  expect(document.querySelector("dialog")?.textContent).toContain("Physics Lab");
  await click("Deny");
  update({kind:"timetable",data:{stage:"error",message:"Approval denied."}});
  update({kind:"busy",active:false});
  expect(actions()).toEqual(["analyze","preview","calendar"]);
  await click("Discard timetable");
  await act(async () => transfer(button("Drop timetable"),"drop",[imageFile("unclear.png")]));
  update({kind:"timetable",data:{stage:"classes",classes:[{...row,uncertain:true}]}});
  update({kind:"busy",active:false});
  expect(actions()).toEqual(["analyze","preview","calendar","analyze"]);
  expect(document.querySelector(".timetable-row")?.getAttribute("data-uncertain")).toBe("true");
});

it("separates timetable file selection and cancellation from regular chat", async () => {
  mockImageRead();
  const picker = document.querySelector<HTMLInputElement>('[aria-label="Select timetable"]')!;
  const open = vi.spyOn(picker,"click").mockImplementation(() => {});
  await click("Drop timetable");
  expect(open).toHaveBeenCalledOnce();
  Object.defineProperty(picker,"files",{value:[imageFile("lab.png")]});
  await act(async () => picker.dispatchEvent(new Event("change",{bubbles:true})));
  update({kind:"busy",active:true});
  await click("Cancel timetable");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"cancel"}});
  update({kind:"timetable",data:{stage:"error",message:"Analysis cancelled."}});
  update({kind:"busy",active:false});
  await click("Discard timetable");
  await act(async () => transfer(document.querySelector("main")!, "drop", [imageFile("other.png")]));
  expect(document.querySelector(".attachment-draft img")?.getAttribute("alt")).toBe("other.png");
});

function transfer(target: Element, kind: "drop" | "paste", files: File[]) {
  const event = new Event(kind, { bubbles: true, cancelable: true });
  Object.defineProperty(
    event,
    kind === "drop" ? "dataTransfer" : "clipboardData",
    {
      value: { files, types: ["Files"], getData: () => "" },
    },
  );
  target.dispatchEvent(event);
  return event;
}
async function dropForFullReview(configured: boolean) {
  update({kind: "ready", model: "test", effort: "medium", details: true, folders: true, gemini: configured ? storedKey : missingKey});
  vi.spyOn(video, "extractFrames").mockResolvedValue([
    { time: "0.50s", name: "Frame", size: 2, transient: true, url: "data:image/jpeg;base64,QUE=" },
  ]);
  Object.assign(URL, { createObjectURL: vi.fn(()=>"blob:test"), revokeObjectURL: vi.fn() });
  const file = new File(["test"], "private.webm", {type:"video/webm"});
  mock.invoke.mockClear();
  await act(async () => transfer(document.querySelector("main")!, "drop", [file]));
  return file;
}

it("sends the full file only through explicit Gemini confirmation", async () => {
  const file = await dropForFullReview(true);
  const packet = new ArrayBuffer(10);
  const encode = vi.spyOn(video, "videoPacket").mockResolvedValue(packet);
  expect(document.querySelector("video[controls]")).toBeTruthy();
  await act(async () => document.querySelector("form.command")!.dispatchEvent(
    new Event("submit", {bubbles:true,cancelable:true})));
  expect(mock.invoke).not.toHaveBeenCalled();
  await click("Send video + audio to Gemini");
  expect(encode).toHaveBeenCalledWith(file, "");
  expect(mock.invoke).toHaveBeenCalledWith("analyze_video", packet);
  expect(mock.invoke).toHaveBeenCalledOnce();
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:test");
  expect(document.querySelector("video, .message img")).toBeNull();
  expect(document.body.textContent).not.toContain("private.webm");
});

it("offers key setup and permits an explicit switch to only stills", async () => {
  await dropForFullReview(false);
  expect(button("Set up Gemini")).toBeTruthy();
  expect(button("Send video + audio to Gemini")).toBeUndefined();
  await click("Frames only");
  expect(mock.invoke).not.toHaveBeenCalled();
  await click("Send selected frames to ChatGPT");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input:{kind:"ask",text:expect.stringContaining("No audio"),images:["QUE="]},
  });
  expect(mock.invoke).toHaveBeenCalledOnce();
});

it("cancels local video preparation on exit without sending", async () => {
  await dropForFullReview(true);
  let finish!: (packet:ArrayBuffer)=>void;
  vi.spyOn(video,"videoPacket").mockImplementation(()=>new Promise(done=>{finish=done;}));
  await click("Send video + audio to Gemini");
  await click("Exit");
  await act(async()=>finish(new ArrayBuffer(1)));
  expect(mock.invoke).not.toHaveBeenCalledWith("analyze_video",expect.anything());
});

it("replaces preview cancellation with runtime cancellation at video handoff", async () => {
  await dropForFullReview(true);
  vi.spyOn(video,"videoPacket").mockResolvedValue(new ArrayBuffer(4));
  let finish!: (value:number[])=>void;
  mock.invoke.mockImplementationOnce(()=>new Promise(done=>{finish=done;}));
  await click("Send video + audio to Gemini");
  expect(mock.invoke).toHaveBeenCalledWith("analyze_video",expect.anything());
  expect(button("Cancel preview")).toBeUndefined();
  await click("Cancel");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"cancel"}});
  await act(async()=>finish([]));
});

it("a profile change during local encoding prevents upload", async () => {
  await dropForFullReview(true);
  let resolve!: (packet:ArrayBuffer)=>void;
  vi.spyOn(video,"videoPacket").mockImplementation(()=>new Promise(done=>{resolve=done;}));
  await click("Send video + audio to Gemini");
  update({kind:"profile_changed"});
  await act(async()=>resolve(new ArrayBuffer(1)));
  expect(mock.invoke).not.toHaveBeenCalledWith("analyze_video", expect.anything());
  expect(document.querySelector("video")).toBeNull();
});

it("shares only reviewed frame samples on explicit send and leaves them out of history", async () => {
  vi.spyOn(video, "extractFrames").mockResolvedValue(
    ["0.50s", "2.50s", "4.50s"].map((time, i) => ({
      time, name: "Sample " + i, size: 2, transient: true,
      url: "data:image/jpeg;base64," + ["QUE=", "QkI=", "Q0M="][i],
    })),
  );
  mock.invoke.mockClear();
  const recording = new File(["video"], "private.webm", { type: "video/webm" });
  await act(async () => transfer(document.querySelector("main")!, "drop", [recording]));
  expect(document.querySelectorAll(".video-frame")).toHaveLength(3);
  await click("Exclude frame at 2.50s");
  expect(mock.invoke).not.toHaveBeenCalled();
  await click("Send selected frames to ChatGPT");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "ask", text: expect.stringContaining("0.50s, 4.50s"), images: ["QUE=", "Q0M="] },
  });
  expect(JSON.stringify(mock.invoke.mock.calls)).not.toContain("private.webm");
  expect(document.querySelector(".message img, .video-draft")).toBeNull();
});

it("refuses mixed recordings and cancels local preview before transmission", async () => {
  const extract = vi.spyOn(video, "extractFrames").mockImplementation((_file, signal) =>
    new Promise((_, reject) => signal.addEventListener("abort", () => reject(signal.reason))),
  );
  const drop = document.querySelector("main")!;
  const file = new File(["video"], "recording.mp4", { type: "video/mp4" });
  mock.invoke.mockClear();
  await act(async () => transfer(drop, "drop", [file, imageFile("other.png")]));
  expect(extract).not.toHaveBeenCalled();
  await act(async () => transfer(drop, "drop", [file]));
  await click("Cancel preview");
  expect(extract.mock.calls[0][1].aborted).toBe(true);
  expect(mock.invoke).not.toHaveBeenCalled();
  expect(document.querySelector(".video-draft")).toBeNull();
});

it("previews picked, dropped and pasted files and sends only the images left in the draft", async () => {
  mockImageRead();
  const picker = document.querySelector<HTMLInputElement>(
    '[aria-label="Select images"]',
  )!;
  const openPicker = vi.spyOn(picker, "click").mockImplementation(() => {});
  await click("Attach images");
  expect(openPicker).toHaveBeenCalledOnce();
  Object.defineProperty(picker, "files", { value: [imageFile("picked.png")] });
  await act(async () =>
    picker.dispatchEvent(new Event("change", { bubbles: true })),
  );
  await act(async () =>
    transfer(document.querySelector("main")!, "drop", [
      imageFile("drop.jpg", "image/jpeg"),
    ]),
  );
  await act(async () =>
    transfer(document.querySelector('[aria-label="Command"]')!, "paste", [
      imageFile("paste.webp", "image/webp"),
    ]),
  );
  expect(
    [...document.querySelectorAll(".attachment-draft img")].map((img) =>
      img.getAttribute("alt"),
    ),
  ).toEqual(["picked.png", "drop.jpg", "paste.webp"]);
  expect(
    mock.invoke.mock.calls.some((args) =>
      JSON.stringify(args).includes('"ask"'),
    ),
  ).toBe(false);
  await click("Remove image 1");
  await click("Send images to ChatGPT");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "ask", text: "", images: ["Zml4dHVyZQ==", "Zml4dHVyZQ=="] },
  });
  expect(document.querySelectorAll(".message img")).toHaveLength(2);
  expect(document.querySelector(".attachment-draft")).toBeNull();
  await click("Cancel");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "cancel" },
  });
  update({ kind: "error", message: "Image analysis failed" });
  update({ kind: "busy", active: false });
  const reuse = document.querySelector<HTMLButtonElement>(
    'button[title="Attach drop.jpg again"]',
  )!;
  await act(async () => reuse.click());
  expect(
    document.querySelector(".attachment-draft img")?.getAttribute("alt"),
  ).toBe("drop.jpg");
});
it("rejects unsupported and oversized files before reading and recovers on valid input", async () => {
  const read = mockImageRead();
  const main = document.querySelector("main")!;
  await act(async () =>
    transfer(main, "drop", [imageFile("unsupported.gif", "image/gif")]),
  );
  expect(document.querySelector("[role=alert]")?.textContent).toContain("PNG");
  const tooLarge = new File(
    [new Uint8Array(2 * 1024 * 1024 + 1)],
    "large.png",
    { type: "image/png" },
  );
  await act(async () => transfer(main, "drop", [tooLarge]));
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "2 MiB",
  );
  expect(read).not.toHaveBeenCalled();
  await act(async () => transfer(main, "drop", [imageFile("valid.png")]));
  expect(read).toHaveBeenCalledOnce();
  expect(document.querySelector("[role=alert]")).toBeNull();
});
it("shows an incomplete task once with its retained evidence and no completion badge", async () => {
  await click("Tasks");
  update({kind:"task", id:"t1", state:"running", steps:[]});
  update({kind:"task", id:"t1", state:"partial", steps:[], result:"Verified list. **Navigation did not occur.**"});
  const cards = document.querySelectorAll(".task");
  expect(cards).toHaveLength(1);
  expect(cards[0].textContent).toContain("partial");
  expect(cards[0].textContent).not.toContain("completed");
  expect(cards[0].textContent).toContain("Verified list.");
  expect(cards[0].textContent).not.toContain("**");
});

it("separates task status, activity filtering and errors", async () => {
  await click("Tasks");
  update({ kind: "task", id: "task1", state: "running", steps: [] });
  await click("Cancel");
  update({
    kind: "task",
    id: "task1",
    state: "completed",
    steps: [],
    result: "verified fixture",
  });
  expect(document.body.textContent).toContain("verified fixture");
  update({ kind: "activity", area: "model", text: "request started" });
  update({ kind: "activity", area: "skill", text: "guide loaded" });
  await click("Activity Console");
  const select = document.querySelector("select")!;
  act(() => {
    select.value = "skill";
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(document.body.textContent).not.toContain("request started");
  expect(document.body.textContent).toContain("guide loaded");
  update({ kind: "error", message: "disconnected" });
  expect(document.querySelector("[role=alert]")?.textContent).toContain(
    "disconnected",
  );
});
it("dismisses withdrawn notices and sends one identity-bound decision", () => {
  update({ kind: "permission", id: "old", path: "fixture", seconds: 30 });
  update({ kind: "dismiss" });
  expect(document.querySelector("dialog")).toBeNull();
  update({ kind: "permission", id: "new", path: "fixture", seconds: 30 });
  const b = button("Approve once");
  act(() => {
    b.click();
    b.click();
  });
  expect(
    mock.invoke.mock.calls.filter((args) =>
      JSON.stringify(args).includes('"decide"'),
    ),
  ).toHaveLength(1);
  expect(mock.invoke).toHaveBeenCalledWith("dispatch", {
    input: { kind: "decide", id: "new", allow: true },
  });
});


it("keeps incomplete worker runs out of successful procedures and clears previous profile tasks", async () => {
  await click("Tasks");
  update({kind:"task", id:"f1", objective:"Fixture inventory", state:"completed",
    steps:[{tool:"analyze_storage",label:"Inspect",state:"verified",historical:true},
           {tool:"summarize_folder",label:"Summarize",state:"planned",historical:false}]});
  expect(document.body.textContent).toContain("1 of 2 verified");
  expect(document.body.textContent).toContain("Paused");
  expect(document.body.textContent).not.toContain("Save as skill");
  expect(document.body.textContent).toContain("Review checkpoint");
  update({kind:"profile_changed"});
  expect(document.body.textContent).not.toContain("Fixture inventory");
});

it.each([false,true])("offers reviewed summaries without persisting private result text (paired %s)", async (paired) => {
  if(paired) update({kind:"chrome",status:"connected"});
  await click("Tasks");
  update({kind:"task",id:"demo",objective:"Sample CPU",state:"completed",
    steps:[{label:"Sample processor usage",tool:"get_cpu_usage",state:"verified",historical:false}],
    result:"PRIVATE_FIXTURE"});
  expect(document.querySelector('[aria-label="Search recent tasks"]')).not.toBeNull();
  expect(document.body.textContent).toContain("Save summary");
  expect(button("Save summary").disabled).toBe(false);
  await click("Save as skill");
  expect(document.body.textContent).not.toContain("PRIVATE_FIXTURE");
  expect(JSON.stringify(localStorage)).not.toContain("PRIVATE_FIXTURE");
});

it("keeps paired notebook recall opt-in and removes it when public web starts", async () => {
  await click("Tools");
  update({kind:"toolbox",data:{profiles:[],grants:[],checkpoint:null,memory:false,notifications:false,automation:null}});
  await click("Open notebook");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"notebook",request:{action:"open"}}});
  update({kind:"chrome",status:"connected"});
  expect(button("Open notebook").disabled).toBe(false);
  expect(document.body.textContent).not.toContain("Enable recall");
  update({kind:"notebook",data:{profile:3,session:42,epoch:1,recall:false,filtered:false,page:0,rows:[]}});
  expect(button("Enable recall").disabled).toBe(false);
  await click("Enable recall");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"notebook",request:{action:"recall",enabled:true,session:42}}});
  update({kind:"public_web",enabled:true});
  expect(document.body.textContent).not.toContain("Enable recall");
  expect(document.body.textContent).toContain("Turn off public web to open your notebook");
});



it("keeps public web access separate from Chrome and asks for exact approval",async()=>{
  update({kind:"ready",model:"model",effort:"medium",details:true,folders:true,web:true});
  await click("Tools");
  await click("Enable public web");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"public_web",enabled:true}});
  update({kind:"web_approval",id:"web",seconds:30,preview:"Fetch https://example.org/article"});
  expect(document.querySelector("dialog")?.textContent).toContain("https://example.org/article");
  await click("Deny");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"web",allow:false}});
});
it.each([false,true])("sends pause only with the selected workflow request (paired %s)", async(paired)=>{
  if(paired) update({kind:"chrome",status:"connected"});
  update({kind:"ready",model:"model",effort:"medium",details:true,folders:true});
  await click("Tasks");
  await click("Pause after step one");
  const field=document.querySelector<HTMLInputElement>("[aria-label=Command]")!;
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,"Check CPU and RAM");
    field.dispatchEvent(new Event("input",{bubbles:true}));
  });
  await click("Send");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"workflow",text:"Check CPU and RAM",pause:true}});
});


it("confirms an individual saved note and never caches it on a profile change",async()=>{
  await click("Tools");
  update({kind:"notebook",data:{profile:3,session:9,epoch:4,recall:false,filtered:false,page:0,rows:[{id:42,kind:"fact",fact:"Sensitive fixture",time:10}]}});
  expect(JSON.stringify(localStorage)).not.toContain("Sensitive fixture");
  await click("Enable recall");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"notebook",request:{action:"recall",enabled:true,session:9}}});
  await click("Forget");
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",{input:{kind:"notebook",request:{action:"forget",session:9,epoch:4,id:42}}});
  await click("Confirm forget");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"notebook",request:{action:"forget",session:9,epoch:4,id:42}}});
  update({kind:"profile_changed"});
  expect(document.body.textContent).not.toContain("Sensitive fixture");
});

it("requires the original folder when recovering a mixed workflow and distinguishes partial results",async()=>{
  await click("Tasks");
  update({kind:"task",id:"f",objective:"Fixture",state:"completed",steps:[
    {label:"Inspect files",tool:"analyze_storage",state:"verified",historical:true,partial:true}
  ]});
  expect(document.body.textContent).toContain("Partial coverage");
  expect(document.body.textContent).not.toContain("Save as skill");
  await click("Tools");
  update({kind:"toolbox",data:{profiles:[],grants:[],notifications:false,memory:false,automation:null,
    checkpoint:{state:"resumable",id:"abcdef0123456789",requires_folder:true,resumable:true,verified_steps:1,total_steps:3,
      plan:{planned_mixed:["get_cpu_usage","analyze_storage"]}}}});
  expect(button("Resume").disabled).toBe(true);
  update({kind:"chrome",status:"connected"});
  expect(button("Resume").disabled).toBe(true);
  const field=document.querySelector<HTMLInputElement>('[aria-label="Original folder path"]')!;
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,"C:\\fixture");
    field.dispatchEvent(new Event("input",{bubbles:true}));
  });
  await click("Resume");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"toolbox",request:{action:"resume",id:"abcdef0123456789",path:"C:\\fixture"}}});
});

it("can review a previous Quick Ask checklist locally without restoring raw tool output",async()=>{
  await act(async()=>root.render(null));
  await act(async()=>root.render(<QuickAsk/>));
  act(()=>mock.hooks.get("quick-visible")!({payload:false as unknown as Update}));
  update({kind:"quick_sent",text:"Check CPU"});
  update({kind:"task",id:"safe",objective:"Resource readings",state:"completed",steps:[{tool:"get_cpu_usage",label:"Sample processor usage",state:"verified",historical:false}],result:"RAW_FIXTURE"});
  update({kind:"quick_sent",text:"Another question"});
  update({kind:"answer",text:"Okay",usage:""});
  mock.invoke.mockClear();
  await click("Previous checklist");
  expect(document.body.textContent).toContain("Sample processor usage");
  expect(document.body.textContent).not.toContain("RAW_FIXTURE");
  expect(mock.invoke).not.toHaveBeenCalledWith("dispatch",expect.anything());
  update({kind:"profile_changed"});
  expect(document.body.textContent).not.toContain("Sample processor usage");
});

it("retains the exact web address as plain text and starts on the safe decision", async () => {
  const prompt = document.querySelector<HTMLInputElement>('[aria-label="Command"]')!;
  act(() => prompt.focus());
  const preview = "one public HTTPS GET. Page excerpts may be sent to ChatGPT. URL: https://weather.gc.ca/" + "x".repeat(900);
  update({kind:"web_approval",id:"weather",seconds:60,preview});
  const dialog = document.querySelector("dialog")!;
  expect(dialog.querySelector("code")?.textContent).toBe(preview);
  expect(dialog.querySelector("a")).toBeNull();
  expect(document.activeElement).toBe(button("Deny"));
  act(() => dialog.dispatchEvent(new Event("cancel", {cancelable:true})));
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"decide",id:"weather",allow:false}});
  expect(document.activeElement).toBe(prompt);
});

it("links the missing Exa key to secure setup without enabling either browsing mode", async () => {
  update({kind:"ready",model:"test",effort:"medium",details:true,folders:true,web:true});
  update({kind:"exa",status:{source:"missing",provider:"exa",saved:false,unreadable:false},message:null});
  update({kind:"public_web",enabled:true});
  update({kind:"error",message:"Search needs a key."});
  mock.invoke.mockClear();
  await click("Set up Exa");
  expect(document.activeElement?.id).toBe("exa-heading");
  expect(document.querySelector<HTMLInputElement>('[aria-label="Exa API key"]')?.type).toBe("password");
  expect(button("Connect Chrome").disabled).toBe(true);
  await click("Connect Chrome");
  await click("Review Public web");
  expect(document.activeElement?.id).toBe("public-web");
  expect(button("Turn off public web")).toBeDefined();
  update({kind:"public_web",enabled:false});
  update({kind:"chrome",status:"connected"});
  expect(button("Enable public web").disabled).toBe(false);
  expect(mock.invoke.mock.calls.flat()).not.toContainEqual(expect.objectContaining({
    input:expect.objectContaining({kind:expect.stringMatching(/^(connect_chrome|public_web|set_exa_key)$/)})
  }));
  await click("Enable public web");
  expect(mock.invoke).toHaveBeenCalledWith("dispatch",{input:{kind:"public_web",enabled:true}});
  update({kind:"public_web",enabled:true});
  expect(document.body.textContent).toContain("Chrome connected · Public web on");
  expect(button("Turn off public web").disabled).toBe(false);
});

it("leaves the reader in place across deltas and completion until Jump to latest", async () => {
  await click("Tasks");
  const pane = document.querySelector("article")!;
  Object.defineProperties(pane, {scrollHeight:{value:1200},clientHeight:{value:300}});
  pane.scrollTo = (options?: ScrollToOptions | number) => { if (options && typeof options !== "number") pane.scrollTop = options.top ?? 0; };
  pane.scrollTop = 125;
  act(() => pane.dispatchEvent(new Event("scroll")));
  update({kind:"delta",text:"Forecast"});
  expect(pane.scrollTop).toBe(125);
  update({kind:"answer",text:"Forecast ready",usage:"example"});
  expect(pane.scrollTop).toBe(125);
  await click("Jump to latest");
  expect(pane.scrollTop).toBeGreaterThanOrEqual(900);
  expect(button("Jump to latest")).toBeUndefined();
});

it("keeps Quick Ask states separate and routes approval review to the workspace", async () => {
  await act(async()=>root.render(null));
  await act(async()=>root.render(<QuickAsk/>));
  act(()=>mock.hooks.get("quick-visible")!({payload:false as unknown as Update}));
  const status = () => document.querySelector(".quick-status")?.textContent;
  update({kind:"busy",active:true});
  expect(status()).toBe("Thinking");
  update({kind:"delta",text:"Toronto"});
  expect(status()).toBe("Replying");
  update({kind:"task",id:"weather",state:"awaiting_approval",steps:[]});
  expect(status()).toContain("Waiting for approval");
  expect(button("Approve once")).toBeUndefined();
  await click("Review in app");
  expect(mock.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"open"}});
});

it("offers only local chart exports for both chat and delegated results",async()=>{
  await click("Tasks");
  const fixture="```chart\n"+JSON.stringify({title:"Run",type:"bar",labels:["A","B"],series:[{name:"East",values:[1,2]}]})+"\n```";
  update({kind:"answer",text:fixture,usage:""});
  update({kind:"task",id:"fixture",state:"completed",steps:[],result:fixture});
  const menus=document.querySelectorAll<HTMLButtonElement>(".chart-tools button[aria-expanded]");
  expect(menus).toHaveLength(2);
  mock.invoke.mockClear();
  for(const button of menus) act(()=>button.click());
  expect(document.querySelectorAll(".chart-choices")).toHaveLength(2);
  expect(mock.invoke).not.toHaveBeenCalled();
});

it("scrolls Settings alone, locks the selected link until interruption and respects reduced motion",async()=>{
  await click("Settings");
  const pane=document.querySelector<HTMLElement>(".desktop-settings")!;
  const nav=document.querySelector<HTMLElement>(".section-index")!;
  const link=(id:string)=>nav.querySelector<HTMLButtonElement>('[data-section="'+id+'"]')!;
  const headings=Array.from(nav.querySelectorAll<HTMLElement>("[data-section]"));
  Object.defineProperties(pane,{clientHeight:{value:350},scrollHeight:{value:1850}});
  headings.forEach((el,i)=>{
    const section=document.getElementById(el.dataset.section!)!;
    const heading=section.querySelector("h3")??section;
    vi.spyOn(heading,"getBoundingClientRect").mockImplementation(()=>({top:14+i*250-pane.scrollTop}) as DOMRect);
  });
  pane.scrollTo=vi.fn();
  pane.scrollBy=vi.fn();
  const active=()=>nav.querySelector<HTMLElement>('[aria-current="location"]')?.dataset.section;
  act(()=>link("providers").click());
  expect(active()).toBe("providers");
  expect(pane.scrollTo).toHaveBeenLastCalledWith({top:1500,behavior:"smooth"});
  act(()=>{pane.scrollTop=300;pane.dispatchEvent(new Event("scroll"));});
  expect(active()).toBe("providers");
  act(()=>link("gemini-heading").click());
  expect(active()).toBe("gemini-heading");
  expect(pane.scrollTo).toHaveBeenLastCalledWith({top:1250,behavior:"smooth"});
  act(()=>pane.dispatchEvent(new WheelEvent("wheel")));
  expect(active()).toBe("pilot");
  expect(pane.scrollTo).toHaveBeenLastCalledWith({top:300,behavior:"instant"});
  act(()=>link("providers").click());
  act(()=>link("providers").dispatchEvent(new KeyboardEvent("keydown",{key:"PageUp",bubbles:true})));
  expect(pane.scrollBy).toHaveBeenCalledWith({top:-350,behavior:"instant"});
  act(()=>link("providers").click());
  act(()=>pane.dispatchEvent(new Event("touchstart")));
  expect(active()).toBe("pilot");
  const before=document.activeElement;
  const old=window.matchMedia;
  try {
    window.matchMedia=()=>({matches:true}) as MediaQueryList;
    act(()=>link("shortcuts").click());
    expect(pane.scrollTo).toHaveBeenLastCalledWith({top:0,behavior:"instant"});
    expect(active()).toBe("shortcuts");
    expect(document.activeElement).toBe(before);
    act(()=>link("exa-heading").click());
    act(()=>{pane.scrollTop=1500;pane.dispatchEvent(new Event("scroll"));});
    expect(active()).toBe("exa-heading");
    act(()=>{pane.scrollTop=300;pane.dispatchEvent(new Event("scroll"));});
    expect(active()).toBe("pilot");
  } finally {window.matchMedia=old;}
});

it("navigates only the Tools pane, including late sections, and lets users interrupt it", async () => {
  await click("Settings");
  await click("Tools");
  const nav = document.querySelector<HTMLElement>('[aria-label="Tools sections"]')!;
  const pane = document.querySelector<HTMLElement>(".tools-view")!.parentElement!;
  const current = () => nav.querySelector<HTMLElement>('[aria-current="location"]')?.dataset.section;
  expect(current()).toBe("public-web");
  update({kind:"toolbox", data:{profiles:[],grants:[],checkpoint:null,memory:false,notifications:false,automation:null}});
  const links = Array.from(nav.querySelectorAll<HTMLButtonElement>("[data-section]"));
  expect(links.map(link => link.dataset.section)).toEqual([
    "public-web", "notebook", "profiles", "permissions", "checkpoint", "automation",
  ]);
  Object.defineProperties(pane, {clientHeight:{value:400}, scrollHeight:{value:1500}});
  // Checkpoint and Automation both clamp to the maximum offset of 1100.
  const offsets = [0, 250, 500, 750, 1120, 1320];
  links.forEach((el,i) => {
    const section = document.getElementById(el.dataset.section!)!;
    vi.spyOn(section.querySelector("h3") ?? section, "getBoundingClientRect")
      .mockImplementation(() => ({top:14 + offsets[i] - pane.scrollTop}) as DOMRect);
  });
  pane.scrollTo = vi.fn();
  pane.scrollBy = vi.fn();
  const scroll = (top:number) => act(() => {
    pane.scrollTop = top;
    pane.dispatchEvent(new Event("scroll"));
  });
  mock.invoke.mockClear();
  links[5].focus();
  act(() => links[5].click());
  expect(document.activeElement).toBe(links[5]);
  expect(pane.scrollTo).toHaveBeenLastCalledWith({top:1100,behavior:"smooth"});
  scroll(370);
  expect(current()).toBe("automation");
  act(() => links[2].click());
  expect(pane.scrollTo).toHaveBeenLastCalledWith({top:500,behavior:"smooth"});
  expect(current()).toBe("profiles");
  act(() => pane.dispatchEvent(new WheelEvent("wheel")));
  expect(current()).toBe("notebook");
  scroll(810);
  expect(current()).toBe("permissions");
  act(() => links[4].click());
  scroll(1099);
  scroll(1100);
  expect(current()).toBe("checkpoint");
  scroll(810);
  scroll(1100);
  expect(current()).toBe("automation");
  act(() => links[0].click());
  expect(pane.scrollTo).toHaveBeenLastCalledWith({top:0,behavior:"smooth"});
  act(() => links[0].dispatchEvent(new KeyboardEvent("keydown",{key:"PageUp",bubbles:true})));
  expect(pane.scrollBy).toHaveBeenCalledWith({top:-400,behavior:"instant"});
  expect(mock.invoke).not.toHaveBeenCalled();
  await click("Settings");
  expect(document.querySelector<HTMLElement>(".section-index [aria-current]")?.dataset.section).toBe("shortcuts");
});
