import {useEffect, useRef, useState} from "react";
import {
  Box3, DirectionalLight, DoubleSide, Group, HemisphereLight, Mesh, MeshStandardMaterial,
  PerspectiveCamera, Raycaster, Scene, Vector2, Vector3, WebGLRenderer,
} from "three";
import {OrbitControls} from "three/addons/controls/OrbitControls.js";
import {Focus, Layers3} from "lucide-react";
import {geometry,pose} from "./geometry";
import {inks,isMotion} from "./Sketch";
import type {Diagram} from "./Diagram";
import {ModelExport} from "./ModelExport";

type Steps = Diagram["steps"];
const partName=(step:Steps[number],i:number)=>step.marks![i].text.trim() || step.label;

function mount(canvas:HTMLCanvasElement, steps:Steps, pick:(name:string)=>void) {
  const renderer=new WebGLRenderer({canvas,antialias:true,alpha:true});
  const scene=new Scene(), root=new Group();
  const camera=new PerspectiveCamera(35,1,.01,2500);
  const controls=new OrbitControls(camera,canvas);
  controls.enablePan=false;
  controls.autoRotateSpeed=1.35;
  const parts:Mesh[]=[];
  const key=new DirectionalLight(0xfff4df,2.1);
  key.position.set(-4,7,4);
  const rim=new DirectionalLight(0xc7dbff,2.6);
  rim.position.set(4,3,-6);
  scene.add(root,key,rim,new HemisphereLight(0xf2f6ff,0x76698c,1.65));

  let frame=0, last=0, seconds=0, speed=1, running=false;
  const moving:Mesh[]=[];
  function animate(){
    for(const part of moving) if(part.visible) pose(part,part.userData.motion,seconds);
  }
  const render=()=>{if(!document.hidden) renderer.render(scene,camera);};
  function tick(now:number) {
    if(now-last>=32){
      const dt = Math.min(65,now-last) * speed / 1000;
      seconds += dt;
      if (controls.autoRotate) controls.update(dt);
      else { animate(); render(); }
      last=now;
    }
    frame=requestAnimationFrame(tick);
  }
  function sync(){
    cancelAnimationFrame(frame);
    controls.autoRotate = running && !moving.some(p=>p.visible);
    last = performance.now();
    animate();
    render();
    if(running && !document.hidden) frame=requestAnimationFrame(tick);
  }
  function fit(){
    const bounds=new Box3();
    for(const part of parts) if(part.visible) {
      if(part.userData.sweep) bounds.union(part.userData.sweep);
      else bounds.expandByObject(part);
    }
    const radius=Math.max(.1,bounds.getSize(new Vector3()).length()/2);
    bounds.getCenter(controls.target);
    // Fit every angle of the default orbit. A bounding sphere wastes most of
    // the viewport for long, thin parts such as a wing or drive shaft.
    const eye=new Vector3(-.66,.28,1).normalize();
    const vertical=1.10/Math.tan(camera.fov*Math.PI/360);
    let distance:number;
    if(moving.some(p=>p.visible)){
      const fov=Math.atan(Math.min(1,camera.aspect)/vertical);
      distance=radius/Math.sin(fov);
    } else {
      const sin=eye.y,cos=Math.hypot(eye.x,eye.z);
      const horizontal=Math.hypot(cos,vertical/camera.aspect);
      distance=radius*.4;
      const point=new Vector3();
      for(const part of parts) {
        if(!part.visible) continue;
        const vertices=part.geometry.attributes.position;
        for(let i=0;i<vertices.count;i++){
          point.fromBufferAttribute(vertices,i).sub(controls.target);
          const r=Math.hypot(point.x,point.z);
          distance=Math.max(distance,point.y*sin+r*horizontal,
            point.y*sin+r*cos+Math.abs(point.y*cos-r*sin)*vertical,
            point.y*sin-r*cos+Math.abs(point.y*cos+r*sin)*vertical);
        }
      }
    }
    camera.position.copy(controls.target).addScaledVector(eye,distance);
    controls.minDistance=radius*.28;
    controls.maxDistance=distance*3;
    camera.near=radius*.003;
    camera.far=distance*5;
    camera.updateProjectionMatrix();
    controls.update();
    render();
  }
  const resize=new ResizeObserver(()=>{
    const w=canvas.clientWidth,h=canvas.clientHeight;
    if(!w || !h) return;
    camera.aspect=w/h;
    camera.updateProjectionMatrix();
    renderer.setPixelRatio(Math.min(devicePixelRatio,1.6,2048/Math.max(w,h)));
    renderer.setSize(w,h,false);
    fit();
  });
  const ray=new Raycaster(),down=new Vector2();
  const start=(e:PointerEvent)=>down.set(e.clientX,e.clientY);
  function inspect(e:PointerEvent){
    if(e.button!==0 || down.distanceTo(new Vector2(e.clientX,e.clientY))>4) return;
    const rect=canvas.getBoundingClientRect();
    ray.setFromCamera(new Vector2(2*(e.clientX-rect.left)/rect.width-1,1-2*(e.clientY-rect.top)/rect.height),camera);
    const hit=ray.intersectObjects(parts.filter(part=>part.visible),false)[0];
    pick(hit?.object.name??"");
  }
  function dispose(){
    cancelAnimationFrame(frame);
    resize.disconnect();
    document.removeEventListener("visibilitychange",sync);
    canvas.removeEventListener("pointerdown",start);
    canvas.removeEventListener("pointerup",inspect);
    controls.removeEventListener("change",render);
    controls.dispose();
    for(const part of parts){
      part.geometry.dispose();
      if(!Array.isArray(part.material)) part.material.dispose();
    }
    renderer.dispose();
  }

  try{
    steps.forEach((step,stage)=>step.marks?.forEach((mark,i)=>{
      if (isMotion(mark)) return;
      const surface=geometry(mark);
      const material=new MeshStandardMaterial({color:inks[mark.ink],emissive:inks[mark.ink],emissiveIntensity:0,
        side:DoubleSide,roughness:.42,metalness:.19});
      const part=new Mesh(surface,material);
      part.name=partName(step,i);
      part.userData.stage=stage;
      const motion=step.marks?.find(m=>isMotion(m)&&m.text===mark.text);
      if(motion) {
        part.userData.motion=motion;
        moving.push(part);
        // Frame the whole path at setup, not the instantaneous position.
        const sweep = new Box3();
        for (let k=0;k<24;k++) {
          pose(part,motion,k*motion.xy[0]/24);
          sweep.expandByObject(part);
        }
        part.userData.sweep=sweep;
        pose(part,motion,0);
      }
      root.add(part);
      parts.push(part);
    }));
    camera.aspect=(canvas.clientWidth||1)/(canvas.clientHeight||1);
    resize.observe(canvas);
    canvas.addEventListener("pointerdown",start);
    canvas.addEventListener("pointerup",inspect);
    controls.addEventListener("change",render);
    document.addEventListener("visibilitychange",sync);
  } catch(error) { dispose(); throw error; }
  return {
    dispose, fit, render,
    show(stage:number,name:string){
      for(const part of parts) {
        part.visible=part.userData.stage<=stage && (!name || part.name===name);
        if(part.material instanceof MeshStandardMaterial) part.material.emissiveIntensity=part.visible && name ? .18 : 0;
      }
      fit();
      sync();
    },
    spin(enabled:boolean,rate:number){running=enabled;speed=rate;sync();},
    reset(){seconds=0;animate();fit();},
    turn(x:number,y:number){
      const v=camera.position.clone().sub(controls.target);
      v.applyAxisAngle(new Vector3(0,1,0),x);
      v.applyAxisAngle(new Vector3(1,0,0).applyQuaternion(camera.quaternion),y);
      camera.position.copy(v.add(controls.target));
      controls.update();
    },
  };
}

export default function ModelScene({diagram,index,spin,speed=1,onPart,reduced,visible}:{
  diagram:Diagram;index:number;spin:boolean;speed?:number;onPart?:(name:string)=>void;reduced:boolean;visible:boolean;
}){
  const {steps}=diagram;
  const canvas=useRef<HTMLCanvasElement>(null);
  const viewer=useRef<ReturnType<typeof mount>|null>(null);
  const [failed,fail]=useState(false);
  const [selected,select]=useState("");
  const previous=useRef("");
  const names=[...new Set(steps.slice(0,index+1).flatMap(step=>
    step.marks?.flatMap((mark,i)=>isMotion(mark)?[]:[partName(step,i)])??[]))];
  const active=names.includes(selected)?selected:"";
  useEffect(()=>{
    if(failed) return;
    const c=canvas.current!;
    try {viewer.current=mount(c,steps,name=>select(prev=>prev===name?"":name));}
    catch {fail(true);return;}
    function lost(){fail(true);}
    c.addEventListener("webglcontextlost",lost);
    return ()=>{c.removeEventListener("webglcontextlost",lost);viewer.current?.dispose();viewer.current=null;};
  },[steps,failed]);
  useEffect(()=>{select("");},[index]);
  useEffect(()=>{viewer.current?.show(index,active);},[index,active,steps]);
  useEffect(()=>{viewer.current?.spin(spin,speed);},[spin,speed,steps]);
  useEffect(()=>{onPart?.(active);},[active,onPart]);
  useEffect(()=>{
    const changed=previous.current!==active;
    previous.current=active;
    if(!changed || reduced || !visible || failed)return;
    // Keep the picking surface and camera coordinates exact while the newly framed view settles.
    const reveal=canvas.current?.animate?.([{opacity:.6},{opacity:1}],{duration:165,easing:"ease-out"});
    return ()=>reveal?.cancel();
  },[active,reduced,visible,failed]);
  if(failed) return <p role="alert">3D rendering is unavailable. Check WebGL 2 support in WebView2 and reopen the drawing. The step descriptions remain available.</p>;
  return <div className="model-scene">
    <canvas ref={canvas} tabIndex={0} aria-label="3D model. Drag to rotate, scroll to zoom, click to isolate a part."
      onKeyDown={e=>{
        if(!e.key.startsWith("Arrow")) return;
        e.preventDefault();
        viewer.current?.turn(e.key==="ArrowLeft"?-.15:e.key==="ArrowRight" ? .15:0,
          e.key==="ArrowUp"?-.15:e.key==="ArrowDown" ? .15:0);
      }}/>
    <div className="model-tools">
      <label><Layers3/><select aria-label="Isolate part" value={active} onChange={e=>select(e.target.value)}>
        <option value="">All parts</option>
        {names.map(name=><option key={name}>{name}</option>)}
      </select></label>
      <button aria-label="Reset camera" title="Reset camera" onClick={()=>viewer.current?.reset()}><Focus/></button>
    </div>
    <ModelExport key={index+":"+active} canvas={canvas} render={()=>viewer.current?.render()}
      diagram={diagram} playing={spin && visible}/>
  </div>;
}
