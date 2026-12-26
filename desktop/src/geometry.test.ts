import {expect,it} from "vitest";
import {Object3D,Vector3} from "three";
import {geometry,pose} from "./geometry";
import {isMotion,type Mark} from "./Sketch";
import jet from "./jet-engine.json";

function part(kind:Mark["kind"],...xy:number[]):Mark {
  return {kind,xy,text:"Custom",ink:"sky"};
}

it("creates finite triangles and normals for all detailed part types",()=>{
  const marks=jet.steps.flatMap(s=>s.marks) as Mark[];
  const surfaces=marks.filter(m=>!isMotion(m));
  expect(surfaces).toHaveLength(43);
  expect(marks.filter(isMotion)).toHaveLength(7);
  const parts = [
    ...surfaces,
    part("box",1,2,3,0,45,90,4,5,6),
    part("sphere",0,0,0,22),part("rod",0,4,0,0,-5,0),
    part("loft",0,0,-60,3,4,0,0,30,10,9,0,1,65,1,1),
    part("mesh",-92,0,0,92,0,0,0,0,21),
  ];
  for(const mark of parts) {
    const g=geometry(mark);
    expect(g.attributes.position.count).toBeGreaterThanOrEqual(3);
    expect(g.attributes.position.array.every(Number.isFinite)).toBe(true);
    expect(g.attributes.normal.array.every(Number.isFinite)).toBe(true);
    expect((g.index?.count??g.attributes.position.count)%3).toBe(0);
    g.dispose();
  }
});

it("uses supplied geometry and local rotations, without a subject lookup",()=>{
  const g=geometry(part("box",21,8,4,0,0,90,60,30,10));
  g.computeBoundingBox();
  expect(g.boundingBox!.getSize(new Vector3()).toArray()).toEqual([30,60,10]);
  expect(g.boundingBox!.getCenter(new Vector3()).toArray()).toEqual([21,8,4]);
  g.dispose();
  const wing=geometry(part("mesh",-92,0,0,92,0,0,0,0,21));
  expect(wing.attributes.position.getZ(2)).toBe(21);
  wing.dispose();
  expect(()=>geometry(part("label",0,0))).toThrow();
});

it("closes both ends of a custom loft and respects tube control points",()=>{
  const body=geometry(part("loft",1,1,-15,4,5,-1,-2,20,8,9));
  body.computeBoundingBox();
  expect(body.boundingBox!.min.toArray()).toEqual([-9,-11,-15]);
  expect(body.boundingBox!.max.toArray()).toEqual([7,7,20]);
  expect(body.index!.count).toBe((2*32+2*30)*3);
  body.dispose();
  const pipe=geometry(part("tube",1,0,0,0,0,10,0,10,10,0));
  pipe.computeBoundingBox();
  expect(pipe.boundingBox!.max.x).toBeCloseTo(10,2);
  expect(pipe.boundingBox!.max.y).toBeGreaterThan(10);
  pipe.dispose();
});

it("keeps crank, link and piston connected through a full cycle, including rewind",()=>{
  const shaft=new Object3D(),rod=new Object3D(),piston=new Object3D();
  const params=[4,0,3,-30,0,15,40];
  for(const t of [0,1,1.3,2,2.78,3,4,0]){
    pose(shaft,part("spin",4,0,3,-30,0,3),t);
    pose(rod,part("link",...params),t);
    pose(piston,part("piston",...params),t);
    const pin=new Vector3(3,-15,0),joint=new Vector3(3,25,0);
    expect(shaft.localToWorld(pin.clone()).distanceTo(rod.localToWorld(pin))).toBeLessThan(1e-8);
    expect(piston.localToWorld(joint.clone()).distanceTo(rod.localToWorld(joint))).toBeLessThan(1e-8);
    if(t===2) expect(piston.position.y).toBeCloseTo(-30);
  }
});

it("translates, expands about a centre and orbits without spinning",()=>{
  const obj=new Object3D();
  pose(obj,part("orbit",4,0,2,0,0,3,7,0,0),1);
  expect(obj.localToWorld(new Vector3(7,0,0)).distanceTo(new Vector3(2,5,0))).toBeLessThan(1e-8);
  pose(obj,part("slide",4,0,4,0,1),1);
  expect(obj.position.toArray()).toEqual([4,0,1]);
  pose(obj,part("pulse",4,0,8,0,0,.25),1);
  expect(obj.localToWorld(new Vector3(12,0,0)).x).toBeCloseTo(13);
});
