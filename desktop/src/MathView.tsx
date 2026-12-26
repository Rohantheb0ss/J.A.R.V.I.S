import {useEffect,useState,type ReactNode} from "react";
import {Sketch,inks,type Mark} from "./Sketch";
import type {Diagram} from "./Diagram";
import "./MathView.css";

// Bounded math typography only. A slash binds adjacent atoms; use braces
// for grouped numerators, denominators or powers. Never evaluate text.
function notation(text:string) {
  text=text.replace(/\s*\/\s*/g,"/");
  let i=0;
  const group=(depth:number, close=""):ReactNode[]=>{
    if(depth>6) throw Error();
    const sequence:ReactNode[]=[];
    function atom():ReactNode {
      const startAtom=i;
      const c=text[i++];
      if(!c || "})]^_/".includes(c)) throw Error();
      if(c==="{") return group(depth+1,"}");
      if(c==="(" || c==="[") {
        const end=c==="("?")":"]";
        return [c,group(depth+1,end),end];
      }
      if(c==="√") return <span key={i} className="radical">√<span>{atom()}</span></span>;
      while(i<text.length && /[\p{L}\d.]/u.test(c) && /[\p{L}\d.]/u.test(text[i])) i++;
      return text.slice(startAtom,i);
    }
    function term(){
      const body:ReactNode[]=[atom()];
      while(text[i]==="^" || text[i]==="_") {
        const op=text[i++];
        const sign=text[i]==="-"||text[i]==="−"?text[i++]:"";
        const script=atom();
        body.push(op==="^"?<sup key={i}>{sign}{script}</sup>:<sub key={i}>{sign}{script}</sub>);
      }
      return body;
    }
    while(i<text.length && text[i]!==close) {
      const left=term();
      if(text[i]==="/"){
        i++;
        sequence.push(<span className="fraction" key={i}><span>{left}</span><span>{term()}</span></span>);
      } else sequence.push(left);
    }
    if(close && text[i++]!==close) throw Error();
    return sequence;
  };
  if (text.length>160 || /[\\$]/.test(text)) throw Error();
  return group(0);
}

export function Formula({text,ink}:{text:string;ink:Mark["ink"]}) {
  try {
    return <div className="equation" style={{color:inks[ink]}} aria-label={text}>{notation(text)}</div>;
  } catch {
    return <div className="equation">{text}<small>Unsupported notation · shown as text</small></div>;
  }
}

type Exercise="right_triangle"|"circle_area"|"quadratic"|"graph";
const names: Record<Exercise,string[]> = {
  right_triangle:["a","b"],circle_area:["r"],quadratic:["a","b","c"],graph:["m","b"],
};
const fmt=(n:number) => String(Number(n.toFixed(2))).replace("-","−");
const signed=(n:number)=>n<0?" − "+fmt(-n):" + "+fmt(n);
const point=(x:number,y:number)=>"("+fmt(x)+", "+fmt(y)+")";

// Use the same numerical inputs for the construction, worked solution and
// narration. Generated captions are not a source of numerical truth.
export function worked(kind:Exercise, [a,b,c]:number[], index:number) {
  const marks:Mark[]=[];
  const stroke=(kind:Mark["kind"],xy:number[],ink:Mark["ink"]="sky",text="")=>marks.push({kind,xy,ink,text});
  const label=(x:number,y:number,s:string)=>stroke("label",[x,y],"chalk",s);
  let lines:string[];
  if(kind==="right_triangle"){
    const scale=Math.min(360/b,185/a), x=330-scale*b/2, y=238-scale*a, end=x+scale*b;
    const hyp=Math.hypot(a,b), square=a*a+b*b;
    const angle=Math.atan2(a,b)*180/Math.PI;
    stroke("area",[x,y,x,238,end,238]);
    stroke("line",[x,y,x,238,end,238]);
    const d=Math.min(14,scale*Math.min(a,b)/3);
    stroke("line",[x,238-d,x+d,238-d,x+d,238],"mint");
    stroke("line",[x,y,end,238],"amber");
    label(x-41,(y+238)/2,"a = "+a);
    label(330,264,"b = "+b);
    label(end+45,238,fmt(angle)+"°");
    label(x,y-20,fmt(90-angle)+"°");
    label(377,(y+238)/2-16,index<2?"c":"c ≈ "+fmt(hyp));
    lines=["a^2 + b^2 = c^2",a+"^2 + "+b+"^2 = "+square,"c = √{"+square+"}"+(Number.isInteger(Math.sqrt(square))?" = ":" ≈ ")+fmt(hyp)];
  } else if(kind==="circle_area") {
    const r=110*a/(a+1);
    stroke("ellipse",[330,150,r,r]);
    stroke("line",[330,150,330+r,150],"amber");
    label(330+r/2,127,"r = "+a);
    lines=["A = πr^2","A = π × "+a+"^2","A = "+a*a+"π ≈ "+fmt(Math.PI*a*a)];
  } else {
    const quad=kind==="quadratic";
    const f=(x:number)=>quad?a*x*x+b*x+c:a*x+b;
    const delta=quad?b*b-4*a*c:0;
    const roots=quad&&delta>=0?[(-b-Math.sqrt(delta))/(2*a),(-b+Math.sqrt(delta))/(2*a)]:[];
    const centre=quad?-b/(2*a):0;
    const span=quad?Math.max(1.2,Math.abs(centre)*1.12,...roots.map(x=>Math.abs(x-centre)*1.35)):3;
    // Include the vertex, intercepts and marked points exactly in the polyline.
    const xs=Array.from({length:27},(_,i)=>centre+span*(i-13)/13);
    xs.push(0,...(quad?roots:[-2,2]));
    xs.sort((x,y)=>x-y);
    const ys=xs.map(f),top=Math.max(1,...ys),bottom=Math.min(-1,...ys);
    const px=(x:number)=>330+235*(x-centre)/span, py=(y:number)=>249-201*(y-bottom)/(top-bottom);
    stroke("line",[80,py(0),580,py(0)],"chalk");
    stroke("line",[px(0),31,px(0),259],"chalk");
    label(598,py(0),"x"); label(px(0),18,"y");
    stroke("line",xs.flatMap(x=>[px(x),py(f(x))]),"sky");
    let lastLabel=-100;
    for(const x of quad?new Set(roots.sort((x,y)=>x-y)):[-2,2]){
      const y=quad?0:f(x);
      stroke("ellipse",[px(x),py(y),5,5],"amber");
      label(px(x),py(y)+(px(x)-lastLabel<110?-22:23),point(x,y));
      lastLabel=px(x);
    }
    lines=quad?[
      fmt(a)+"x^2"+signed(b)+"x"+signed(c)+" = 0",
      "Δ = b^2 − 4ac = "+delta,
      delta<0?"No real roots":delta===0?"x ≈ "+fmt(roots[0]):"x = {−b ± √Δ}/{2a} ≈ "+roots.map(fmt).join(", ")
    ]:["y = "+fmt(a)+"x"+signed(b),"f(−2) = "+fmt(f(-2))+"   f(2) = "+fmt(f(2)),point(-2,f(-2))+"  →  "+point(2,f(2))];
  }
  return {line:lines[index],result:lines[2],marks};
}

export function MathView({diagram,index,reduced,onCaption}:{
  diagram:Diagram;index:number;reduced:boolean;onCaption?:(text:string)=>void;
}){
  const {steps}=diagram;
  const first=steps[0].marks?.[0];
  const kind=first?.kind as Exercise;
  const inputs=names[kind];
  const [fields,setFields]=useState(()=>first?.xy.map(String)??[]);
  const positive=kind==="right_triangle"||kind==="circle_area";
  const numbers=fields.map(Number);
  const invalid=inputs && numbers.some((n,i)=>fields[i]==="" || !Number.isInteger(n) ||
    Math.abs(n)>50 || (positive && n<=0) || (kind==="quadratic" && i===0 && n===0));
  const exercise=inputs && !invalid ? worked(kind,numbers,index) : null;
  const context=exercise ? inputs.map((name,i)=>name+" = "+numbers[i]).join(", ")+". "+
    (index===2 ? exercise.line : exercise.line+". "+exercise.result) : inputs ? "Check the input values." : "";
  const caption=context.replace(/√\{(\d+)\}/g,"√$1").replaceAll("{","(").replaceAll("}",")") || "";
  useEffect(()=>{onCaption?.(caption);},[onCaption,caption]);
  if(inputs) return <>
    <div className="math-inputs">
      {inputs.map((name,i)=><label key={name}>{name}
        <input aria-label={name} type="number" step="1" min={positive?1:-50} max={50}
          value={fields[i]} onChange={e=>setFields(fields.map((v,j)=>i===j?e.target.value:v))}/>
      </label>)}
      <button onClick={()=>setFields(first!.xy.map(String))}>Reset values</button>
    </div>
    {exercise ? <>
      <Sketch steps={[{label:steps[index].label,caption,marks:exercise.marks}]} index={0} playing animate={false}/>
      <Formula text={exercise.line} ink="mint"/>
    </> : <p role="alert">{positive?"Use whole lengths from 1 to 50.":"Use integers from −50 to 50."}
      {kind==="quadratic" && " The leading coefficient cannot be zero."}</p>}
  </>;
  const formula=steps[index].marks?.find(m=>m.kind==="formula");
  const drawing=steps.map(step=>({...step,marks:step.marks?.filter(m=>m.kind!=="formula")}));
  return <>
    {drawing.slice(0,index+1).some(step=>step.marks?.length) &&
      <Sketch steps={drawing} index={index} playing animate={!reduced}/>}
    {formula && <Formula text={formula.text} ink={formula.ink}/>}
  </>;
}
