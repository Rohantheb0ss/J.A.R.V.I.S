// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Skills, type SkillData } from "./Skills";

let root: Root;
const request = vi.fn();
const consumed = vi.fn();
const list: SkillData = { discovery: true, installed: [], available: [] };
const first = "Check current system resources.\n1. Inspect memory usage.";
const title = "How is my computer doing?";
const meta = {name: "health-check", description: title, version: "1.0.1"};
const installed = { ...list, installed: [{data: meta, enabled: true, procedure: {text: first, previous: "1.0.0"}}] };

function render(data: SkillData, draft?: string) {
  act(() => root.render(<Skills data={data} busy={false} request={request} draft={draft} onDraftConsumed={consumed}/>));
}

function setField(selector: string, text: string) {
  const field = document.querySelector<HTMLInputElement | HTMLTextAreaElement>(selector)!;
  act(() => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), "value")!.set!.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function click(label: string) {
  const button = [...document.querySelectorAll("button")].find(b => b.textContent?.trim() === label);
  expect(button).toBeDefined();
  act(() => button!.click());
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  root = createRoot(document.body.appendChild(document.createElement("div")));
  request.mockClear();
  consumed.mockClear();
});
afterEach(() => {
  act(() => root.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

it("keeps a task draft local through edits and sends a separate single-use review decision", () => {
  render(list, first);
  expect(consumed).toHaveBeenCalledTimes(1);
  render(list);
  expect(document.querySelector("textarea")?.value).toBe(first);
  setField('[name="name"]', meta.name);
  setField('[name="description"]', title);
  setField("textarea", "Inspect disk space.");
  expect(request).not.toHaveBeenCalled();
  click("Review skill");
  expect(request).toHaveBeenCalledExactlyOnceWith({action:"draft", name: meta.name, description:title, procedure:"Inspect disk space.", base:null});
  render({...list, error: "Use a shorter description."});
  expect(document.querySelector("textarea")?.value).toBe("Inspect disk space.");
  render({...list, review: {action:"save", name:meta.name, id:"examined", files:[{path:"SKILL.md",text:"<script>bad()</script>"}]}});
  expect(document.querySelector("dialog script")).toBeNull();
  expect(document.querySelector("dialog code")?.textContent).toContain("<script>");
  click("Save disabled");
  expect(request).toHaveBeenLastCalledWith({action:"decide", id:"examined", allow:true});
  render({...installed, saved:meta.name});
  expect(document.querySelector("textarea")).toBeNull();
  expect(request).toHaveBeenCalledTimes(2);
});

it("binds edits and rollback to the displayed version, leaving imported packages alone", () => {
  render(installed);
  expect(document.body.textContent).toContain("1.0.1");
  click("Edit");
  expect(document.querySelector<HTMLInputElement>('[name="name"]')?.readOnly).toBe(true);
  expect(document.querySelector("textarea")?.value).toBe(first);
  setField("textarea", "Inspect disks and memory.");
  click("Review skill");
  expect(request).toHaveBeenCalledWith({action:"draft", name: meta.name, description:title, procedure:"Inspect disks and memory.", base:"1.0.1"});
  click("Discard");
  click("Restore 1.0.0");
  expect(request).toHaveBeenLastCalledWith({action:"rollback", name:meta.name, base:"1.0.1"});
  render({...installed,review:{action:"rollback",name:meta.name,id:"restore",current:first,files:[{path:"SKILL.md",text:"Inspect disk space."}]}});
  expect(document.querySelector("dialog")?.textContent).toContain(first);
  click("Cancel");
  expect(request).toHaveBeenLastCalledWith({action:"list"});
  render({...list, installed:[{data:meta, enabled:true}]});
  expect(document.body.textContent).not.toContain("Restore");
  expect(document.body.textContent).not.toContain("Edit");
});
