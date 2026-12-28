// @vitest-environment jsdom
import { act, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Sidebar, SidebarBody, SidebarLink } from "./components/ui/sidebar";
import { Chat, AttachmentStrip, useImageDrag } from "./Chat";
import { ResponseMarkdown } from "./Markdown";

let root: ReturnType<typeof createRoot>;
const media = Object.assign(new EventTarget(), { matches: false });
const observers = new Set<() => void>();
const draw = (el: ReactNode) => act(() => root.render(el));
const get = (selector: string) => document.querySelector<HTMLElement>(selector)!;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("matchMedia", () => media);
  vi.stubGlobal("ResizeObserver", class {
    constructor(private callback: () => void) {}
    observe() { observers.add(this.callback); }
    disconnect() { observers.delete(this.callback); }
  });
  root = createRoot(document.body.appendChild(document.createElement("div")));
});

afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
  media.matches = false;
  observers.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("keeps sidebar controls and icons in place on keyboard expansion, navigation and Escape", () => {
  function Rail() {
    const [page, setPage] = useState("Home");
    return <Sidebar><SidebarBody quiet>
      {["Home", "Tasks"].map(name => <SidebarLink key={name} label={name} active={page === name}
        icon={<svg />} onClick={() => setPage(name)} />)}
    </SidebarBody></Sidebar>;
  }
  draw(<Rail />);
  const nav = get("nav");
  const tasks = get("button[aria-label=Tasks]");
  const icon = tasks.firstElementChild;
  const offset = vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockReturnValue(120);
  act(() => tasks.focus());
  expect(nav.dataset.open).toBe("true");
  act(() => tasks.click());
  expect(nav.querySelector("[aria-current=true]")).toBe(tasks);
  expect(nav.style.getPropertyValue("--selection-y")).toContain("120px");
  offset.mockRestore();
  act(() => { tasks.dispatchEvent(new KeyboardEvent("keydown", {key:"Escape", bubbles:true})); });
  expect(nav.dataset.open).toBe("false");
  expect(document.activeElement).toBe(tasks);
  expect(tasks.firstElementChild).toBe(icon);
});

it("resets successful copy feedback, retains failures for retry and cleans up the timer", async () => {
  vi.useFakeTimers();
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  draw(<ResponseMarkdown text={"```rust\nlet a = 3;\n```"} />);
  const button = get(".code-block button");
  await act(async () => button.click());
  expect(button.textContent).toContain("Copied");
  expect(button.querySelector(".lucide-check")).toBeTruthy();
  act(() => vi.advanceTimersByTime(2200));
  expect(button.textContent).toContain("Copy code");
  writeText.mockRejectedValueOnce(new Error("denied"));
  await act(async () => button.click());
  expect(button.textContent).toContain("Copy failed");
  await act(async () => button.click());
  expect(button.textContent).toContain("Copied");
  draw(null);
  expect(vi.getTimerCount()).toBe(0);
});

it("fades only overflowing table edges and tracks horizontal scroll and resize", () => {
  draw(<ResponseMarkdown text={"|Name|Size|\n|---|---|\n|file|5|"} />);
  const box = get(".table-scroll");
  expect(box.tabIndex).toBe(0);
  Object.defineProperties(box, {
    clientWidth: {value: 240, configurable: true},
    scrollWidth: {value: 500},
  });
  const resize = () => act(() => observers.forEach(fn => fn()));
  resize();
  expect(box.hasAttribute("data-more-right")).toBe(true);
  expect(box.hasAttribute("data-more-left")).toBe(false);
  const scroll = (left: number) => act(() => {
    box.scrollLeft = left;
    box.dispatchEvent(new Event("scroll"));
  });
  scroll(85);
  expect(box.hasAttribute("data-more-left")).toBe(true);
  expect(box.hasAttribute("data-more-right")).toBe(true);
  scroll(260);
  expect(box.hasAttribute("data-more-right")).toBe(false);
  Object.defineProperty(box, "clientWidth", {value: 500});
  resize();
  expect(box.hasAttribute("data-more-left")).toBe(false);
  draw(null);
  expect(observers.size).toBe(0);
});


const base = {
  disabled: false, reduced: false, reuseImage: vi.fn(), showDiagram: vi.fn(),
  messages: [{ id: 1, from: "You", text: "Hello" }], stream: "", streamId: undefined,
};

it("keeps one assistant row through chunks and final Markdown without replaying entrances on return", () => {
  const seen = { current: 0 };
  const animate = vi.fn(() => ({ cancel: vi.fn() }));
  Object.defineProperty(HTMLElement.prototype, "animate", { value: animate, configurable: true });
  try {
    for (const stream of ["Hi", "Hi **again**"]) {
      draw(<article><Chat {...base} seen={seen} stream={stream} streamId={2} /></article>);
      expect(document.querySelectorAll(".message")).toHaveLength(2);
    }
    expect(document.querySelectorAll('.message[data-author="user"]')).toHaveLength(1);
    expect(document.querySelector('.message[data-author="assistant"] [role="status"]')).toBeTruthy();
    const row = document.querySelectorAll(".message")[1];
    const messages = [...base.messages, { id: 2, from: "J.A.R.V.I.S.", text: "Hi **again**", usage: "test" }];
    const final = <article><Chat {...base} seen={seen} messages={messages} /></article>;
    draw(final);
    expect(document.querySelectorAll(".message")[1]).toBe(row);
    expect(row.querySelector("strong")?.textContent).toBe("again");
    expect(row.querySelector('[role="status"]')).toBeNull();
    expect(document.querySelectorAll(".message summary")).toHaveLength(1);
    expect(animate).toHaveBeenCalledTimes(2);
    draw(null);
    draw(final);
    expect(animate).toHaveBeenCalledTimes(2);
    draw(<article><Chat {...base} seen={seen} messages={messages} reduced stream="new" streamId={3} /></article>);
    expect(animate).toHaveBeenCalledTimes(2);
  } finally {
    Reflect.deleteProperty(HTMLElement.prototype, "animate");
  }
});

it.each([false, true])("follows late layout only near the bottom and jumps back on request, reduced=%s", reduced => {
  const seen = { current: 0 };
  function render(stream: string) {
    draw(<div className="preview-scroll"><Chat {...base} seen={seen} stream={stream} streamId={2} reduced={reduced}/></div>);
  }
  render("Hello");
  const box = get(".preview-scroll");
  let height = 820;
  Object.defineProperties(box, {
    clientHeight: {value: 320},
    scrollHeight: {get: () => height},
    scrollTo: {value: vi.fn(({top}) => { box.scrollTop = top; })},
  });
  const resize = () => act(() => observers.forEach(fn => fn()));
  resize();
  expect(box.scrollTop).toBe(500);
  box.scrollTop = 110;
  act(() => { box.dispatchEvent(new Event("scroll")); });
  expect(get(".jump-latest")).toBeNull();
  height = 880;
  render("Hello again");
  const jump = get(".jump-latest");
  expect(jump.textContent).toContain("Jump to latest");
  height = 930;
  render("Hello again!");
  resize();
  expect(get(".jump-latest")).toBe(jump);
  expect(box.scrollTop).toBe(110);
  act(() => jump.click());
  expect(box.scrollTo).toHaveBeenCalledWith({top:610, behavior: reduced ? "auto" : "smooth"});
  act(() => { box.dispatchEvent(new Event("scrollend")); });
  expect(get(".jump-latest")).toBeNull();
  height = 1020;
  resize();
  expect(box.scrollTop).toBe(700);
  draw(null);
  expect(observers.size).toBe(0);
});

it("preserves a reader's position through task-only changes and a return to the same transcript", () => {
  const seen = { current: 0 };
  const page = (heading: string) => <article><h2>{heading}</h2><Chat {...base} seen={seen}/></article>;
  draw(page("Tasks"));
  const box = get("article");
  Object.defineProperties(box, {clientHeight: {value: 200}, scrollHeight: {value: 1200}});
  box.scrollTop = 330;
  act(() => { box.dispatchEvent(new Event("scroll")); });
  draw(page("Filtered"));
  expect(box.scrollTop).toBe(330);
  expect(get(".jump-latest")).toBeNull();
  draw(null);
  draw(page("Tasks"));
  expect(get("article").scrollTop).toBe(330);
  expect(get(".jump-latest")).toBeNull();
});

it("keeps surviving thumbnails mounted when an earlier duplicate filename is removed", () => {
  const images = ["a", "b", "c"].map(url => ({ name: "Test.png", size: 1, url }));
  function Draft() {
    const [items, setItems] = useState(images);
    return <AttachmentStrip images={items} reduced remove={index => setItems(items.filter((_, i) => i !== index))} />;
  }
  draw(<Draft />);
  const second = get("img[src=b]");
  const remove = get("button[aria-label='Remove image 1']");
  act(() => { remove.focus(); remove.click(); });
  expect(document.querySelectorAll("img")).toHaveLength(2);
  expect(get("img")).toBe(second);
  expect(document.activeElement).toBe(get("button[aria-label='Remove image 1']"));
});

it("highlights only supported image or single recording drags, clearing on timetable, drop, blur and disable", () => {
  function Composer({enabled = true, slots = 3}: {enabled?: boolean; slots?: number}) {
    const dragging = useImageDrag(enabled, slots);
    return <main><section className="body"><div className="timetable-target"/><form data-drag={dragging}/></section></main>;
  }
  draw(<Composer/>);
  const form = get("form");
  function over(type: string, target = form) {
    const event = new Event("dragover", {bubbles:true});
    Object.assign(event, {dataTransfer:{items:[{kind:"file", type}]}});
    act(() => { target.dispatchEvent(event); });
  }
  draw(<Composer slots={1}/>);
  const batch = new Event("dragover", {bubbles:true});
  Object.assign(batch,{dataTransfer:{items:Array(2).fill({kind:"file",type:"image/png"})}});
  act(()=>{form.dispatchEvent(batch);});
  expect(form.dataset.drag).toBe("false");
  over("video/webm");
  expect(form.dataset.drag).toBe("false");
  draw(<Composer/>);
  over("video/mp4");
  expect(form.dataset.drag).toBe("true");
  over("video/webm", get(".timetable-target"));
  expect(form.dataset.drag).toBe("false");
  over("image/gif");
  expect(form.dataset.drag).toBe("false");
  over("image/png");
  expect(form.dataset.drag).toBe("true");
  over("image/png", get(".timetable-target"));
  expect(form.dataset.drag).toBe("false");
  over("image/jpeg");
  act(() => { form.dispatchEvent(new Event("drop", {bubbles:true})); });
  expect(form.dataset.drag).toBe("false");
  over("image/webp");
  act(() => { window.dispatchEvent(new Event("blur")); });
  expect(form.dataset.drag).toBe("false");
  over("image/png");
  draw(<Composer enabled={false}/>);
  expect(form.dataset.drag).toBe("false");
});

it("keeps an interrupted smooth jump at the reader's new position and clears a withdrawn draft", () => {
  const seen = { current: 0 };
  const render = (stream: string) => draw(<article>
    <Chat {...base} seen={seen} stream={stream} streamId={stream ? 2 : undefined}/>
  </article>);
  render("A");
  const box = get("article");
  Object.defineProperties(box, {
    clientHeight: {value: 320}, scrollHeight: {value: 1150}, scrollTo: {value: vi.fn()},
  });
  box.scrollTop = 140;
  act(() => { box.dispatchEvent(new Event("scroll")); });
  render("AB");
  act(() => get(".jump-latest").click());
  box.scrollTop = 260;
  act(() => {
    box.dispatchEvent(new WheelEvent("wheel", {deltaY:-50}));
    box.dispatchEvent(new Event("scrollend"));
  });
  render("ABC");
  expect(box.scrollTop).toBe(260);
  expect(get(".jump-latest")).toBeTruthy();
  render("");
  expect(get(".jump-latest")).toBeNull();
  expect(box.scrollTop).toBe(260);
});

it("does not restore a previous profile's reading position after session reset", () => {
  const seen = { current: 0 };
  const page = <article><Chat {...base} seen={seen}/></article>;
  draw(page);
  const box = get("article");
  Object.defineProperties(box, {clientHeight: {value: 220}, scrollHeight: {value: 1100}});
  box.scrollTop = 270;
  act(() => { box.dispatchEvent(new Event("scroll")); });
  draw(null);
  seen.current = 0;
  draw(page);
  expect(get("article").scrollTop).toBe(0);
  expect(get(".jump-latest")).toBeNull();
});
