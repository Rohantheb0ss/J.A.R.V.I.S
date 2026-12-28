// Only data crosses the Markdown boundary. No expressions, markup or URLs are executed.
export type Kind = "line" | "bar" | "scatter" | "function";
export type Chart = {
  title: string; type: Kind; x: string; y: string; notes: string[];
  labels?: string[];
  series: { name:string; unit:string; points:[string,string|null][] }[];
};
export type View = {type: Kind; hidden:number[]; start:number; end:number};

const plain = (v:unknown, max=90):v is string => typeof v==="string" && !!v.trim() &&
  v.length<=max && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f\u202a-\u202e\u2066-\u2069]/.test(v);
const object = (v:unknown):v is Record<string,unknown> => !!v && typeof v==="object" && !Array.isArray(v);
const decimal = (v:unknown) => (typeof v==="number" || typeof v==="string") &&
  String(v).length<=52 && /^-?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(String(v))
  && Math.abs(Number(v))<=1e100 && (Number(v)!==0 || !/[1-9]/.test(String(v).split(/[Ee]/)[0]));

export function chartData(raw:unknown):Chart | null {
  if (!object(raw) || !plain(raw.title,150) || !Array.isArray(raw.series) ||
    !raw.series.length || raw.series.length>8) return null;
  const {type,labels,source,note,partial}=raw;
  if (type!=="line" && type!=="bar" && type!=="function" && type!=="scatter") return null;
  const paired = type==="scatter" || type==="function";
  if (paired ? labels!==undefined : !Array.isArray(labels) || !labels.length ||
      labels.length>1024 || !labels.every(label=>plain(label,120))) return null;
  const x=raw.x??(paired?"X":"Category"), y=raw.y??(paired?"Y":"Value");
  if (!plain(x) || !plain(y) || (source!==undefined && !plain(source,300)) ||
      (note!==undefined && !plain(note,300)) || (partial!==undefined && typeof partial!=="boolean")) return null;
  const notes:string[]=[];
  if (type==="function") notes.push("Calculated samples");
  if (partial) notes.push("Partial coverage");
  if (source) notes.push("Source: "+source);
  if (note) notes.push(String(note));
  const series:Chart["series"]=[];
  let count=0;
  for(const item of raw.series) {
    if (!object(item) || !plain(item.name) || item.unit!==undefined && !plain(item.unit,36) ||
        series.some(s=>s.name===item.name && s.unit===(item.unit??""))) return null;
    const values=paired?item.points:item.values;
    if (!Array.isArray(values) || !values.length || (!paired && values.length!==(labels as string[]).length)
        || (count+=values.length)>2048 || (paired?item.values:item.points)!==undefined) return null;
    const points:[string,string|null][]=[];
    for(const [i,value] of values.entries()) {
      if (paired && (!Array.isArray(value) || value.length!==2 || !decimal(value[0]))) return null;
      const n=paired?value[1]:value;
      if(n!==null && !decimal(n)) return null;
      points.push([paired?String(value[0]):String(i),n===null?null:String(n)]);
    }
    series.push({name:item.name,unit:String(item.unit??""),points});
  }
  return {type,title:raw.title,x,y,labels:labels as string[]|undefined,series,notes};
}

export function parseChart(source:string) {
  if (source.length>65536) return null;
  try {
    // Preserve the original numeric spelling on runtimes with JSON source support.
    return chartData(JSON.parse(source, (_:string,v:unknown,context?:{source?:string})=>
      typeof v==="number" ? context?.source ?? String(v) : v));
  } catch { return null; }
}

export function tableChart(rows:string[][]) {
  if(rows.length<2 || rows.length>1025 || rows[0].length<2 || rows[0].length>9 ||
      !rows.every(r=>r.length===rows[0].length)) return null;
  const [headers,...body]=rows;
  if (!body.some(r=>r.slice(1).some(Boolean))) return null;
  return chartData({title:headers.length===2?headers[1].slice(0,90)+" by "+headers[0].slice(0,50):"Values by "+headers[0],
    type:"bar",x:headers[0],labels:body.map(r=>r[0]),
    series:headers.slice(1).map((name,i)=>({name,values:body.map(r=>r[i+1]||null)}))});
}

export const seriesTitle = ({name,unit}:Chart["series"][number]) => unit ? name+" ("+unit+")" : name;
export function domain(chart:Chart) {
  return chart.labels?.map((_,i)=>i) ??
    Array.from(new Set(chart.series.flatMap(s=>s.points.map(([x])=>Number(x))))).sort((a,b)=>a-b);
}

// Both formats consume these exact rows. Mark validated measurements separately
// so untrusted text that resembles spreadsheet formulas is never exempted.
type Cell = string | null | {numeric:string};
const numberCell=(v:string|null)=>v===null?null:{numeric:v};
export function dataRows(c:Chart):Cell[][] {
  if (c.labels) return [
    [c.x,...c.series.map(seriesTitle)],
    ...c.labels.map((label,i)=>[label,...c.series.map(s=>numberCell(s.points[i][1]))])
  ];
  return [
    [c.type==="function"?"Series (calculated samples)":"Series",c.x,c.y,"Unit"],
    ...c.series.flatMap(s=>s.points.map(([x,y])=>[s.name,numberCell(x),numberCell(y),s.unit]))
  ];
}

export const rawCell=(c:Cell) => c===null?"":typeof c==="string"?c:c.numeric;
export function csvText(chart:Chart) {
  function format(cell:Cell) {
    if (typeof cell!=="string" || !cell) return rawCell(cell);
    const protect=/^[\s\u200b-\u200f]*[=+\-@＝＋－＠]|^[\t\r\n]/u.test(cell);
    return '"'+(protect?"'":"")+cell.replace(/\r\n?|\n/g,"\r\n").replaceAll('"','""')+'"';
  }
  return "\ufeff"+dataRows(chart).map(row=>row.map(format).join(",")).join("\r\n")+"\r\n";
}
