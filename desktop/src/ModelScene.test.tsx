// @vitest-environment jsdom
import {act} from "react";
import {createRoot} from "react-dom/client";
import {afterEach,expect,it,vi} from "vitest";
import type {Mesh,MeshStandardMaterial,Scene} from "three";
import type {Diagram} from "./Diagram";
import ModelScene from "./ModelScene";
import piston from "./piston.json";

const gpu=vi.hoisted(()=>({render:vi.fn(),dispose:vi.fn()}));
vi.mock("three",async original=>({
  ...await original<typeof import("three")>(),
  WebGLRenderer:class {render=gpu.render;dispose=gpu.dispose;}
}));

afterEach(()=>{vi.unstubAllGlobals();});

it("emphasizes the isolated mesh, returns to all parts and cancels motion on hide without replacing the canvas",()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  vi.stubGlobal("ResizeObserver",class {observe(){} disconnect(){}});
  const host=document.createElement("div"),root=createRoot(host);
  const render=(reduced=false,visible=true)=>act(()=>{
    root.render(<ModelScene diagram={piston as Diagram} index={0} spin={false} reduced={reduced} visible={visible}/>);
  });
  render();
  try {
    const canvas=host.querySelector("canvas")!;
    const cancel=vi.fn(),animate=vi.fn(()=>({cancel}));
    Object.assign(canvas,{animate});
    const choose=(name:string)=>act(()=>{
      const select=host.querySelector("select")!;
      select.value=name;
      select.dispatchEvent(new Event("change",{bubbles:true}));
    });
    const scene=gpu.render.mock.lastCall![0] as Scene;
    const pin=scene.getObjectByName("Offset pin") as Mesh;
    const shaft=scene.getObjectByName("Shaft") as Mesh;
    const material=pin.material as MeshStandardMaterial;
    choose("Offset pin");
    expect(pin.visible && !shaft.visible).toBe(true);
    expect(material.emissive.getHex()*material.emissiveIntensity).toBeGreaterThan(0);
    choose("");
    expect(pin.visible && shaft.visible).toBe(true);
    expect(material.emissive.getHex()*material.emissiveIntensity).toBe(0);
    expect(animate).toHaveBeenCalledTimes(2);
    render(false,false);
    expect(cancel).toHaveBeenCalledTimes(2);
    render(true);
    choose("Shaft");
    expect(shaft.visible && !pin.visible).toBe(true);
    expect(animate).toHaveBeenCalledTimes(2);
    expect(host.querySelector("canvas")).toBe(canvas);
    act(()=>{canvas.dispatchEvent(new Event("webglcontextlost"));});
    expect(host.querySelector('[role="alert"]')).toBeTruthy();
    expect(gpu.dispose).toHaveBeenCalledOnce();
  } finally {act(()=>root.unmount());}
});

it("prepares all model stages only on request and releases the local Save link on dismissal",async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  vi.stubGlobal("ResizeObserver",class {observe(){} disconnect(){}});
  const create=vi.fn((_file: Blob | MediaSource)=>"blob:local-model"),revoke=vi.fn();
  vi.stubGlobal("URL",class extends URL {static createObjectURL=create; static revokeObjectURL=revoke;});
  const clicked=vi.spyOn(HTMLAnchorElement.prototype,"click").mockImplementation(()=>{});
  const host=document.createElement("div"),root=createRoot(host);
  const choose=async (name:string)=>act(async()=>{
    const button=[...host.querySelectorAll("button")].find(el=>el.textContent?.includes(name));
    expect(button).toBeDefined();
    button!.click();
  });
  try {
    act(()=>root.render(<ModelScene diagram={piston as Diagram} index={0} spin={false} reduced visible/>));
    await choose("Export");
    expect(create).not.toHaveBeenCalled();
    expect(host.querySelector("a[download]")).toBeNull();
    await choose("Model JSON");
    const link=host.querySelector<HTMLAnchorElement>("a[download]")!;
    expect(link.download).toBe("jarvis-model.json");
    expect(link.getAttribute("href")).toBe("blob:local-model");
    expect(clicked).not.toHaveBeenCalled();
    expect(create).toHaveBeenCalledOnce();
    const file=create.mock.calls[0][0] as Blob;
    const content=await new Promise<string>((resolve,reject)=>{
      const reader=new FileReader();
      reader.onload=()=>resolve(String(reader.result));
      reader.onerror=()=>reject(reader.error);
      reader.readAsText(file);
    });
    expect(JSON.parse(content)).toEqual(piston);
    await choose("Close");
    expect(host.querySelector("a[download]")).toBeNull();
    expect(revoke).toHaveBeenCalledWith("blob:local-model");
  } finally {act(()=>root.unmount()); clicked.mockRestore();}
});
