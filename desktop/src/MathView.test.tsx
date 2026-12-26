// @vitest-environment jsdom
import {act} from "react";
import {createRoot} from "react-dom/client";
import {it,expect,afterEach,vi} from "vitest";
import type {Diagram} from "./Diagram";
import {MathView, worked} from "./MathView";
import samples from "./math-examples.json";

Object.assign(globalThis,{IS_REACT_ACT_ENVIRONMENT:true});
const examples=samples as Diagram[];
const triangle=examples[0];
const mount=document.createElement("div");
let tree:ReturnType<typeof createRoot>;
afterEach(()=>{if(tree)act(()=>tree.unmount());});

it("changes the geometry, angles, labels and local calculation together",()=>{
  tree=createRoot(mount);
  const note=vi.fn();
  act(()=>tree.render(<MathView diagram={triangle} index={2} reduced onCaption={note}/>));
  const oldPath=mount.querySelector(".pen-line")!.getAttribute("d");
  expect(mount.querySelector(".equation")!.textContent).toContain("5");
  const field=mount.querySelectorAll("input")[1];
  act(()=>{
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!.call(field,"8");
    field.dispatchEvent(new Event("input",{bubbles:true}));
  });
  expect(mount.querySelector(".pen-line")!.getAttribute("d")).not.toBe(oldPath);
  expect(mount.textContent).toContain("8.54");
  expect(mount.textContent).toContain("20.56°");
  expect(note).toHaveBeenLastCalledWith(expect.stringContaining("73"));
  act(()=>tree.render(<MathView diagram={triangle} index={0} reduced onCaption={note}/>));
  expect(note).toHaveBeenLastCalledWith(expect.stringContaining("8.54"));
});

it("derives radius, discriminant and plotted samples locally",()=>{
  expect(worked("circle_area",[4],2).line).toContain("50.27");
  expect(worked("quadratic",[1,-5,6],2).line).toContain("2");
  expect(worked("quadratic",[1,-5,6],2).line).toContain("3");
  expect(worked("quadratic",[1,0,2],2).line).toContain("No real");
  const graph=worked("graph",[-3,4],2);
  expect(graph.line).toContain("(2, −2)");
  const path=graph.marks.find(m=>m.kind==="line" && m.ink==="sky")!.xy;
  for(const {xy:[x,y]} of graph.marks.filter(m=>m.kind==="ellipse"))
    expect(path.some((n,i)=>i%2===0 && n===x && path[i+1]===y)).toBe(true);
});

it("typesets grouped fractions, powers, roots and subscripts with inert text only",()=>{
  tree=createRoot(mount);
  const show=(text:string)=>act(()=>tree.render(<MathView reduced index={0} diagram={{title:"Demo",layout:"math",
    steps:[{label:"Step",caption:"caption",marks:[{kind:"formula",ink:"sky",text,xy:[]}]}]}}/>));
  show("x_1 = √{a^2 + b^2}/{2a}");
  for(const selector of ["sup","sub",".radical",".fraction"]) expect(mount.querySelector(selector)).not.toBeNull();
  show("<img onerror=alert()>\\evil");
  expect(mount.querySelector("img")).toBeNull();
  expect(mount.textContent).toContain("Unsupported");
});
