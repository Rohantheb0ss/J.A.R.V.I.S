import {
  BoxGeometry, BufferGeometry, CatmullRomCurve3, CylinderGeometry, ExtrudeGeometry,
  Float32BufferAttribute, LatheGeometry, MathUtils, Shape, SphereGeometry,
  TorusGeometry, TubeGeometry, Vector2, Vector3, Euler, Quaternion,
} from "three";
import type { Mark } from "./Sketch";

// Each profile ring uses the same vertex order. Connect neighbouring rings
// with quads, then close the two ends with triangle fans.
function loft(p: number[]) {
  const positions:number[] = [], triangles:number[] = [];
  const segments=32;
  for (let i=0; i<p.length; i+=5) {
    const base=positions.length/3;
    for(let k=0;k<segments;k++) {
      const angle=k*Math.PI*2/segments;
      positions.push(p[i]+p[i+3]*Math.cos(angle),p[i+1]+p[i+4]*Math.sin(angle),p[i+2]);
      if (base) {
        const a=base+k,b=base+(k+1)%segments;
        triangles.push(a-segments,b-segments,a, a,b-segments,b);
      }
    }
  }
  const last=positions.length/3-segments;
  for(let i=1;i<segments-1;i++) triangles.push(0,i+1,i,last,last+i,last+i+1);
  const g=new BufferGeometry();
  g.setAttribute("position",new Float32BufferAttribute(positions,3));
  g.setIndex(triangles);
  g.computeVertexNormals();
  return g;
}

// Called only for Rust-validated model parts. No external assets or executable expressions.
export function geometry({kind,xy:p}:Mark):BufferGeometry {
  const point=(i:number)=>new Vector3().fromArray(p,i);
  const posed=(g:BufferGeometry)=>g.applyQuaternion(
    new Quaternion().setFromEuler(new Euler(...p.slice(3,6).map(MathUtils.degToRad))))
    .translate(p[0],p[1],p[2]);
  const profile=()=>Array.from({length:(p.length-7)/2},(_,i)=>new Vector2(p[7+i*2],p[8+i*2]));
  switch(kind) {
    case "box": return posed(new BoxGeometry(p[6],p[7],p[8]));
    case "sphere": return new SphereGeometry(p[3],32,20).translate(p[0],p[1],p[2]);
    case "ellipsoid": return posed(new SphereGeometry(1,40,24).scale(p[6],p[7],p[8]));
    case "ring": return posed(new TorusGeometry(p[6],p[7],12,56));
    case "cylinder":
    case "rod": {
      const a=point(0),b=point(3),middle=a.clone().lerp(b,.5);
      const g=new CylinderGeometry(p[7]??2,p[6]??2,a.distanceTo(b),40);
      const orientation=new Quaternion().setFromUnitVectors(new Vector3(0,1,0),b.sub(a).normalize());
      return g.applyQuaternion(orientation).translate(middle.x,middle.y,middle.z);
    }
    case "lathe": return posed(new LatheGeometry(profile(),64,0,MathUtils.degToRad(p[6])));
    case "extrude": return posed(new ExtrudeGeometry(new Shape(profile()),{
      depth:p[6],bevelEnabled:false,
    }).translate(0,0,-p[6]/2));
    case "tube": {
      const path=Array.from({length:(p.length-1)/3},(_,i)=>point(1+i*3));
      return new TubeGeometry(new CatmullRomCurve3(path),path.length*6,p[0],12,false);
    }
    case "loft": return loft(p);
    case "mesh": {
      const g=new BufferGeometry();
      g.setAttribute("position",new Float32BufferAttribute(p,3));
      g.computeVertexNormals();
      return g;
    }
    default: throw new Error("Unsupported 3D shape");
  }
}

export const isMotion = (m:Mark) => ["spin","orbit","pulse","slide","piston","link"].includes(m.kind);
const axes = [new Vector3(1,0,0),new Vector3(0,1,0),new Vector3(0,0,1)];

// Geometry already contains world coordinates. Derive absolute transforms from
// one shared clock so pausing, dropping frames or rewinding cannot cause drift.
export function pose(part:{position:Vector3; quaternion:Quaternion; scale:Vector3}, motion:Mark, seconds:number){
  const [period,phase,x,y,z,a,length] = motion.xy;
  const angle = Math.PI * (seconds*2/period + phase/180);
  const sine = Math.sin(angle);
  const {position,quaternion,scale} = part;
  position.set(x,y,z);
  quaternion.identity();
  scale.setScalar(1);
  if (motion.kind==="slide") {
    position.multiplyScalar(sine);
  } else if (motion.kind==="pulse") {
    scale.setScalar(1+a*sine);
    position.multiplyScalar(-a*sine);
  } else if (motion.kind==="piston" || motion.kind==="link") {
    // Crank axis +Z, piston slides on +Y. Reference pose at top dead centre.
    const dx = a*sine, dy = a*Math.cos(angle);
    if(motion.kind==="piston"){
      position.set(0,dy+Math.sqrt(length*length-dx*dx)-a-length,0);
    } else {
      quaternion.setFromAxisAngle(axes[2],-Math.asin(dx/length));
      position.y+=a;
      position.applyQuaternion(quaternion).negate();
      position.x+=x-dx; position.y+=y+dy; position.z+=z;
    }
  } else {
    quaternion.setFromAxisAngle(axes[a-1],angle);
    if(motion.kind==="orbit") {
      // Orbit a shared reference point, retaining orientation towards the light.
      const [,,,,,,cx,cy,cz] = motion.xy;
      position.set(cx-x,cy-y,cz-z).applyQuaternion(quaternion);
      position.x+=x-cx; position.y+=y-cy; position.z+=z-cz;
      quaternion.identity();
    } else {
      position.applyQuaternion(quaternion).negate();
      position.x+=x; position.y+=y; position.z+=z;
    }
  }
}
