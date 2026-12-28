// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { QuickAsk, QuickAskPreview } from "./QuickAsk";

const bridge = vi.hoisted(() => ({
  handlers: new Map<string, (event: { payload: unknown }) => void>(),
  invoke: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, fn: (event: { payload: unknown }) => void) => {
    bridge.handlers.set(name, fn);
    return () => bridge.handlers.delete(name);
  },
}));

let root: Root;
const input = () => document.querySelector<HTMLInputElement>('[aria-label="Quick Ask"]')!;
const button = (label: string) => document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!;
const emit = (name: string, payload: unknown) => act(() => bridge.handlers.get(name)!({ payload }));
const hides = () => bridge.invoke.mock.calls.filter(([name,args]) => name === "quick_control" && args.command.action === "hide");
const escape = (isComposing = false) => act(() => {
  document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key:"Escape", bubbles:true, isComposing }));
});
async function open() {
  await act(async () => root.render(<QuickAsk/>));
  emit("quick-visible", true);
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  vi.useFakeTimers();
  bridge.invoke.mockReset().mockResolvedValue(undefined);
  root = createRoot(document.body.appendChild(document.createElement("div")));
});
afterEach(async () => {
  await act(async () => root.unmount());
  document.body.replaceChildren();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("focuses immediately on either side of the cursor and abandons an exit when the shortcut reopens", async () => {
  await open();
  expect(document.activeElement).toBe(input());
  expect(document.querySelector("main")?.dataset.above).toBe("true");
  escape(true);
  act(() => vi.advanceTimersByTime(500));
  expect(hides()).toHaveLength(0);
  escape();
  expect(hides()).toHaveLength(0);
  emit("quick-visible", null);
  emit("quick-visible", false);
  act(() => vi.advanceTimersByTime(500));
  expect(hides()).toHaveLength(0);
  expect(document.querySelector("main")?.dataset.above).toBe("false");
  expect(document.activeElement).toBe(input());
  act(() => { button("Hide").click(); button("Hide").click(); });
  act(() => vi.advanceTimersByTime(500));
  expect(hides()).toHaveLength(1);
  expect(bridge.invoke.mock.calls.some(([name]) => name === "dispatch")).toBe(false);
});

it("retires a pending dismissal on native hide or unmount without taking focus back", async () => {
  await open();
  escape();
  emit("quick-visible", null);
  const other = document.body.appendChild(document.createElement("button"));
  other.focus();
  act(() => vi.advanceTimersByTime(500));
  expect(document.activeElement).toBe(other);
  expect(hides()).toHaveLength(0);
  other.blur();
  emit("quick-visible", false);
  escape();
  await act(async () => root.render(null));
  act(() => vi.advanceTimersByTime(500));
  expect(hides()).toHaveLength(0);
  expect(bridge.handlers.size).toBe(0);
});

it("honors reduced motion and dispatches only one native hide per opening", async () => {
  vi.stubGlobal("matchMedia", () => ({matches:true}));
  await open();
  emit("quick-close", null);
  expect(hides()).toHaveLength(1);
  escape();
  expect(hides()).toHaveLength(1);
  emit("quick-visible", null);
  emit("quick-visible", false);
  escape();
  expect(hides()).toHaveLength(2);
});

it("does not raise the main window for a late panel error after native dismissal", async () => {
  let rejectPanel!: () => void;
  bridge.invoke.mockImplementation((command,args) => {
    if (command==="quick_control" && args.command.action==="panel")
      return new Promise((_,reject) => { rejectPanel=()=>reject("window hidden"); });
    return Promise.resolve();
  });
  await open();
  emit("quick-visible", null);
  await act(async () => rejectPanel());
  expect(bridge.invoke).not.toHaveBeenCalledWith("quick_control",{command:{action:"open"}});
});

it("keeps Escape usable after starting dictation and only shows listening on native confirmation", async () => {
  await open();
  bridge.invoke.mockImplementation(command => command === "dictate" ? new Promise(() => {}) : Promise.resolve());
  await act(async () => {
    const start = button("Dictate with Gemini Live");
    start.focus();
    start.click();
  });
  expect(document.querySelector(".glass-orb.connecting")).toBeTruthy();
  const id = bridge.invoke.mock.calls.find(([command]) => command === "dictate")![1].id;
  expect(bridge.handlers.has("dictation-state")).toBe(false);
  emit("quick-dictation-state", {id, state:"connecting"});
  emit("quick-dictation-state", {id, state:"listening"});
  expect(document.querySelector(".glass-orb.listening")).toBeTruthy();
  emit("quick-dictation-state", {id, state:"processing"});
  expect(document.querySelector(".glass-orb.thinking")).toBeTruthy();
  escape();
  expect(hides()).toHaveLength(1);
  emit("quick-visible", null);
  expect(bridge.invoke).toHaveBeenCalledWith("dictation_control", {id, finish:false});
  expect(bridge.invoke.mock.calls.some(([name]) => name === "dispatch")).toBe(false);
});

it("runs the Quick Ask preview locally without window, provider or microphone commands", async () => {
  await act(async () => root.render(<QuickAskPreview reduced={false}/>));
  const toggle = document.querySelector<HTMLButtonElement>("button[aria-expanded]")!;
  expect(toggle.type).toBe("button");
  act(() => toggle.click());
  expect(document.querySelector(".quick-bar .command-rim")).toBeTruthy();
  expect(button("Dictate with Gemini Live")).toBeNull();
  act(() => toggle.click());
  act(() => vi.advanceTimersByTime(500));
  expect(document.querySelector(".quick-bar")).toBeNull();
  await act(async () => root.render(<QuickAskPreview reduced/>));
  act(() => toggle.click());
  act(() => toggle.click());
  expect(document.querySelector(".quick-bar")).toBeNull();
  expect(bridge.handlers.size).toBe(0);
  expect(bridge.invoke).not.toHaveBeenCalled();
});

it("retains partial task evidence through an approval handoff and never decides from Quick Ask",async()=>{
  await open();
  emit("assistant",{kind:"task",id:"w",state:"awaiting_approval",steps:[
    {label:"Read results",tool:"get_storage_usage",state:"verified",partial:true},
  ]});
  expect(document.querySelector(".quick-response .step")?.textContent).toContain("partial");
  const review=document.querySelector<HTMLButtonElement>(".quick-status button");
  expect(review).not.toBeNull();
  act(()=>review!.click());
  expect(bridge.invoke).toHaveBeenCalledWith("quick_control",{command:{action:"open"}});
  expect(bridge.invoke.mock.calls.some(([name])=>name==="dispatch")).toBe(false);
  emit("assistant",{kind:"task",id:"w",state:"completed",steps:[
    {label:"Read results",tool:"get_storage_usage",state:"verified",partial:true},
  ]});
  expect(document.querySelector(".quick-response .run-state")?.textContent).toContain("Partial coverage");
  expect(document.querySelector(".quick-status button")).toBeNull();
});

const motion = () => bridge.invoke.mock.calls.filter(([cmd,arg]) =>
  cmd==="quick_control" && arg.command.action==="motion").at(-1)?.[1].command.mode;

it("trails only with an empty, active prompt and stops on dismissal",async()=>{
  await open();
  expect(motion()).toBe("follow");
  expect(bridge.handlers.has("quick-gaze")).toBe(true);
  const type=(value:string)=>act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(input(),value);
    input().dispatchEvent(new Event("input",{bubbles:true}));
  });
  type("keep still");
  expect(motion()).toBe("eyes");
  type("");
  expect(motion()).toBe("follow");
  act(()=>window.dispatchEvent(new Event("blur")));
  expect(motion()).toBe("off");
  act(()=>window.dispatchEvent(new Event("focus")));
  expect(motion()).toBe("follow");
  emit("assistant",{kind:"answer",text:"Reading"});
  expect(motion()).toBe("eyes");
  emit("quick-side",false);
  expect(document.querySelector("main")?.dataset.above).toBe("false");
  expect(document.activeElement).toBe(input());
  escape();
  expect(motion()).toBe("off");
  emit("quick-visible",null);
  act(()=>window.dispatchEvent(new Event("focus")));
  expect(motion()).toBe("off");
});

it("keeps the native shortcut still with reduced motion",async()=>{
  vi.stubGlobal("matchMedia",()=>({matches:true}));
  await open();
  expect(motion()).not.toBe("follow");
  expect(motion()).not.toBe("eyes");
  expect(document.activeElement).toBe(input());
});

it("offers final chart exports without dispatching a new Quick Ask request",async()=>{
  const fixture="```chart\n"+JSON.stringify({title:"Run",type:"bar",labels:["A","B"],series:[{name:"East",values:[1,2]}]})+"\n```";
  await open();
  emit("assistant",{kind:"delta",text:fixture});
  expect(document.querySelector(".data-chart")).toBeNull();
  emit("assistant",{kind:"answer",text:fixture});
  bridge.invoke.mockClear();
  act(()=>document.querySelector<HTMLButtonElement>(".chart-tools button[aria-expanded]")!.click());
  expect(document.querySelector(".chart-choices")?.textContent).toContain("Save chart as PNG");
  expect(bridge.invoke).not.toHaveBeenCalled();
});
