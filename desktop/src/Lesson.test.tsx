// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, it, expect, vi } from "vitest";
import { DiagramWindow, Illustration, sampleDiagram, type Diagram } from "./Diagram";
import lessons from "./lessons.json";

const mock = vi.hoisted(()=>({invoke:vi.fn(),changed:()=>{}}));
vi.mock("@tauri-apps/api/core",()=>({invoke:mock.invoke}));
vi.mock("@tauri-apps/api/event",()=>({listen:async (_:string,f:()=>void)=>{mock.changed=f;return ()=>{};}}));
let root:Root;
const sample=(layout:Diagram["layout"])=>(lessons as Diagram[]).find(s=>s.layout===layout)!;
const button=(label:string)=>[...document.querySelectorAll("button")].find(b=>b.textContent===label || b.ariaLabel===label)!;
const click=async (name:string)=>{await act(async()=>button(name).click());};
beforeEach(()=>{
  Object.assign(globalThis,{IS_REACT_ACT_ENVIRONMENT:true});
  document.body.replaceChildren(document.createElement("div"));
  vi.stubGlobal("matchMedia",()=>({matches:false}));
  mock.invoke.mockReset().mockResolvedValue(null);
  root=createRoot(document.body.firstElementChild!);
});
afterEach(()=>{
  act(()=>root.unmount());
  vi.unstubAllGlobals();
});

it("keeps explanations hidden, scores once, reviews only missed concepts and drafts on request",async()=>{
  await act(async()=>root.render(<Illustration diagram={sample("quiz")}/>));
  expect(document.body.textContent).not.toContain("150 million");
  act(()=>{button("8 seconds").click();button("About 8 minutes").click();});
  expect(document.body.textContent).toContain("150 million");
  await click("Next");
  await click("Gravity");
  await click("Next");
  await click("The Moon");
  await click("Review");
  expect(document.body.textContent).toContain("1 / 3 correct");
  expect(document.querySelectorAll(".missed-topic")).toHaveLength(2);
  expect(mock.invoke).not.toHaveBeenCalled();
  await click("Map missed topics");
  const [command,{text}]=mock.invoke.mock.calls[0];
  expect(command).toBe("lesson_draft");
  expect(text).toContain("Seasons");
  expect(text).toContain(sample("quiz").steps[0].caption);
  expect(text).toContain("chose 8 seconds, expected About 8 minutes");
  expect(text).not.toContain("Gravity");
  expect(text.length).toBeLessThanOrEqual(1200);
  await click("Restart");
  expect(button("Next").disabled).toBe(true);
  expect(document.body.textContent).toContain("0 / 3 correct");
});

it("expands and collapses a branch, navigates with keys, and remembers its leaf when returning",async()=>{
  mock.invoke.mockResolvedValueOnce(sample("mindmap"));
  await act(async()=>root.render(<DiagramWindow/>));
  await click("Chemical");
  await click("Chemical");
  expect(button("Fuel")).toBeUndefined();
  act(()=>button("Chemical").dispatchEvent(new KeyboardEvent("keydown",{key:"ArrowRight",bubbles:true})));
  await click("Fuel");
  await click("Zoom in");
  await click("Explain selection");
  expect(mock.invoke).toHaveBeenLastCalledWith("lesson_draft",{text:expect.stringMatching(/Chemical.*Fuel/)});
  mock.invoke.mockResolvedValueOnce(sample("quiz"));
  await act(async()=>mock.changed());
  await click("Back to map");
  expect(button("Fuel").getAttribute("aria-pressed")).toBe("true");
});

it("uses only local voices, pauses with the drawing and cancels speech on unmount",async()=>{
  const local={lang:"en-GB",localService:true};
  const speech=Object.assign(new EventTarget(),{getVoices:()=>[{lang:"en-US",localService:false},local],
    speak:vi.fn(),cancel:vi.fn(),pause:vi.fn(),resume:vi.fn()});
  vi.stubGlobal("speechSynthesis",speech);
  vi.stubGlobal("SpeechSynthesisUtterance",class {constructor(public text:string){}});
  await act(async()=>root.render(<Illustration diagram={sampleDiagram}/>));
  await click("Read aloud");
  expect(speech.speak.mock.calls[0][0].voice).toBe(local);
  await click("Pause");
  expect(speech.pause).toHaveBeenCalledOnce();
  await click("Play");
  expect(speech.resume).toHaveBeenCalledOnce();
  expect(speech.speak).toHaveBeenCalledOnce();
  await act(async()=>root.render(null));
  expect(speech.cancel).toHaveBeenCalled();
});

it("does not invoke remote voices, submit private content or run a draft automatically",async()=>{
  const speech=Object.assign(new EventTarget(),{getVoices:()=>[{lang:"en-US",localService:false}],speak:vi.fn()});
  vi.stubGlobal("speechSynthesis",speech);
  await act(async()=>root.render(<Illustration diagram={sample("mindmap")}/>));
  expect(button("Read aloud")).toBeUndefined();
  expect(mock.invoke).not.toHaveBeenCalled();
  mock.invoke.mockRejectedValueOnce(new Error("untrusted error"));
  await click("Quiz");
  expect(document.body.textContent).toContain("Couldn’t open the draft");
  expect(document.body.textContent).not.toContain("untrusted error");
  expect(speech.speak).not.toHaveBeenCalled();
});

it("highlights the drawn layer for a hovered or focused label without changing playback",async()=>{
  await act(async()=>root.render(<Illustration diagram={sampleDiagram}/>));
  await click("Condensation");
  const label=button("Evaporation");
  const highlight=()=>document.querySelector('.sketch > g[data-highlighted=true] title')?.textContent;
  act(()=>label.focus());
  expect(highlight()).toBe("Evaporation");
  act(()=>label.blur());
  expect(highlight()).toBeUndefined();
  act(()=>{label.dispatchEvent(new MouseEvent("mouseover",{bubbles:true}));});
  expect(highlight()).toBe("Evaporation");
  act(()=>{label.dispatchEvent(new MouseEvent("mouseout",{bubbles:true}));});
  expect(highlight()).toBeUndefined();
  expect(button("Condensation").getAttribute("aria-current")).toBe("step");
  expect(button("Play")).toBeDefined();
  expect(document.querySelectorAll(".sketch > g")).toHaveLength(2);
  expect(mock.invoke).not.toHaveBeenCalled();
});

it("stops automatic sketch playback on a change to reduced motion and keeps the current stage",async()=>{
  await act(async()=>root.render(<Illustration diagram={sampleDiagram}/>));
  await click("Condensation");
  await click("Play");
  vi.stubGlobal("matchMedia",()=>({matches:true}));
  act(()=>{window.dispatchEvent(new StorageEvent("storage",{key:"display.liquid-glass"}));});
  expect(document.querySelector(".drawing-frame")?.getAttribute("data-still")).toBe("true");
  expect(document.querySelector(".tracing")).toBeNull();
  expect(button("Condensation").getAttribute("aria-current")).toBe("step");
  expect(button("Play")).toBeDefined();
});

it("pauses the whole presentation when hidden, including its guidance marker",async()=>{
  const hidden=vi.spyOn(document,"hidden","get").mockReturnValue(false);
  try {
    await act(async()=>root.render(<Illustration diagram={sample("guide")}/>));
    hidden.mockReturnValue(true);
    act(()=>{document.dispatchEvent(new Event("visibilitychange"));});
    expect(document.querySelector(".drawing-frame")?.getAttribute("data-hidden")).toBe("true");
    expect(document.querySelector(".sketch")?.getAttribute("data-paused")).toBe("true");
    expect(button("Select Light source")).toBeTruthy();
  } finally {hidden.mockRestore();}
});
