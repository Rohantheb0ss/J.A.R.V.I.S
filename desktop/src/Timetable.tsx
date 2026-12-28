import {useEffect, useRef, useState} from "react";
import {CalendarDays, Trash2} from "lucide-react";
import type {Attachment} from "./attachments";
import "./timetable.css";

const days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const zones = ["Asia/Dubai","Asia/Kolkata","Asia/Singapore","Asia/Tokyo","UTC",
  "Europe/London","Europe/Berlin","Europe/Rome","Europe/Paris","America/Toronto",
  "America/New_York","America/Chicago","America/Winnipeg","America/Denver",
  "America/Edmonton","America/Los_Angeles","America/Vancouver","Australia/Sydney"];
const key = "timetable.preferences.v1";
const defaults = {calendar:"primary", start:"", end:"", zone:"", pattern:"", anchor:"", reminder:"30", auto:false};
type Preferences = typeof defaults;
function preferences(): Preferences {
  try {
    const saved = JSON.parse(localStorage.getItem(key) || "null");
    if (saved && Object.keys(defaults).every(k => typeof saved[k] === typeof defaults[k as keyof Preferences]))
      return saved;
  } catch { /* Storage is optional. */ }
  return defaults;
}

type Row = {
  subject:string; day:number|null; start:string; end:string; room:string|null;
  week:string|null; uncertain:boolean; exclusions:string[]; reminder:number|null;
};
const empty: Row = {subject:"",day:null,start:"",end:"",room:null,week:null,uncertain:true,exclusions:[],reminder:null};
type Preview = { count:number; rows:{first:string;last:string;count:number;reminder_at:string}[] };
type Report = {
  row_findings?: (string|null)[];
  account:string; planned:number; occurrences:number; preview:string;
  revisions:string[]; created:string[]; skipped:string[]; failed:string[]; uncertain:string[];
};
export type TimetableData =
  | {stage:"classes";classes:Row[]}
  | {stage:"preview";preview:Preview}
  | {stage:"report";report:Report;save:boolean}
  | {stage:"error";message:string};

export function TimetableTarget({model, disabled, select}: {
  model:string; disabled:boolean; select:(files:File[])=>void;
}) {
  const picker = useRef<HTMLInputElement>(null);
  return <div className="timetable-target">
    <button type="button" disabled={disabled} aria-describedby="timetable-disclosure"
      onClick={()=>picker.current?.click()}
      onDrop={event=>{
        event.preventDefault();
        event.stopPropagation();
        if (!disabled) select(Array.from(event.dataTransfer.files));
      }}>
      <CalendarDays />Drop timetable
    </button>
    <input ref={picker} type="file" hidden accept="image/png,image/jpeg,image/webp"
      aria-label="Select timetable" onChange={event=>{
        const files = Array.from(event.target.files ?? []);
        event.target.value = "";
        if (files.length && !disabled) select(files);
      }}/>
    <small id="timetable-disclosure">Drop here or choose one image to send it to {model} for analysis. Calendar changes require approval.</small>
  </div>;
}

// A local view of an entered interval. Occurrences and conflicts come only
// from the validated sheet and the matching Calendar check.
export function ClassInterval({row, zone, finding}: {
  row: Pick<Row, "day" | "start" | "end">; zone:string; finding?:string|null
}) {
  const minutes=(value:string)=>{
    const [h,m]=value.split(":").map(Number);
    return h*60+m;
  };
  const from=minutes(row.start), to=minutes(row.end);
  const valid=row.day && days[row.day-1] && from>=0 && to<=1440 && from<to;
  return <>
    {valid ? <div className="class-interval">
      <span>{days[row.day!-1]} · {row.start}–{row.end} · {to-from} min{zone && " · "+zone}</span>
      <div aria-hidden="true"><i style={{left:from/14.4+"%",width:(to-from)/14.4+"%"}}/></div>
    </div> : null}
    {finding && <p className="class-finding">Skip · {finding}</p>}
  </>;
}

function Results({report,save}:{report:Report;save:boolean}) {
  const groups = [
    ["Changes from prior imports",report.revisions],
    ["Created and verified",report.created],
    ["Skipped",report.skipped],
    ["Failed",report.failed],
    ["Uncertain · check Google before doing anything else",report.uncertain],
  ] as const;
  return <section aria-live="polite">
    <h3>{save ? "Import results" : "Calendar check"} · {report.account}</h3>
    {save ? <p>Verified {report.created.length} of {report.planned} planned classes.</p> :
      <p>Proposed: {report.planned} classes · {report.occurrences} occurrences</p>}
    {groups.map(([name,items])=>items.length > 0 && <div key={name} className="calendar-outcome" data-outcome={name.split(" ")[0]}>
      <strong>{name} ({items.length})</strong>
      <ul>{items.map((item,i)=><li key={i}>{item}</li>)}</ul>
    </div>)}
    {!save && <details><summary>View proposed batch</summary><pre>{report.preview}</pre></details>}
  </section>;
}

export function Timetable({image,data,busy,chromeMode,canWrite,canRead,visible,request,cancel,close,settings}:{
  image?:Attachment; data?:TimetableData; busy:boolean; canWrite:boolean; canRead:boolean;
  visible:boolean; chromeMode:boolean; request:(body:Record<string,unknown>)=>void; cancel:()=>void;
  close:()=>void; settings:()=>void;
}) {
  const [prefs,setPrefs] = useState(preferences);
  const [rows,setRows] = useState<Row[]>([]);
  const [preview,setPreview] = useState<Preview>();
  const [report,setReport] = useState<Report>();
  const [error,setError] = useState("");
  const [saved,setSaved] = useState(false);
  const [edited,setEdited] = useState<number>();
  useEffect(()=>{
    if (edited === undefined) return;
    const timer=window.setTimeout(()=>setEdited(undefined),1400);
    return ()=>clearTimeout(timer);
  },[edited]);
  const automatic = useRef(false);
  const checked = useRef<TimetableData>(undefined);
  const finished = data?.stage === "report" && data.save;
  const sheet = { ...prefs, reminder: Number(prefs.reminder), anchor: prefs.pattern==="alternating" ? prefs.anchor : null,
    classes:rows };
  const {auto: _auto,...details} = sheet;
  const complete = !!(prefs.start && prefs.end && prefs.calendar.trim() && prefs.zone && prefs.pattern &&
    (prefs.pattern==="weekly" || prefs.anchor) && prefs.reminder !== "" &&
    rows.length && rows.every(r=>!r.uncertain && r.subject.trim() && r.day && r.start && r.end && r.week));
  function invalidate() {
    automatic.current = false;
    setPreview(undefined);
    setReport(undefined);
    setError("");
    setSaved(false);
    setEdited(undefined);
  }
  function edit(index:number, patch:Partial<Row>) {
    invalidate();
    setEdited(index);
    setRows(rows.map((row,i)=>i===index ? {...row,...patch} : row));
  }
  function change(patch:Partial<Preferences>) {
    invalidate();
    setPrefs({...prefs,...patch});
  }
  function savePreferences() {
    try {
      localStorage.setItem(key, JSON.stringify(prefs));
      setSaved(true);
    } catch { setError("Local preferences could not be saved."); }
  }
  useEffect(()=>{
    if (!data) return;
    if (data.stage==="classes") {
      setRows(data.classes);
      automatic.current = prefs.auto && !chromeMode;
    } else if (data.stage==="preview") {
      setPreview(data.preview);
    } else if (data.stage==="report") {
      setReport(data.report);
    } else {
      automatic.current = false;
      setError(data.message);
    }
  },[data]);
  useEffect(()=>{
    if (!visible || busy || !complete) return;
    if (data?.stage==="classes" && rows===data.classes && checked.current!==data) {
      checked.current=data;
      request({action:"preview",sheet:details});
    } else if (automatic.current && data?.stage==="preview" && preview===data.preview) {
      automatic.current = false;
      if (canWrite && !chromeMode) request({action:"calendar",sheet:details,save:true});
    }
  },[data,rows,preview,visible,busy,complete,canWrite,chromeMode]);
  const field = (label:string,name:keyof Omit<Preferences,"auto">,type:string) =>
    <label>{label}<input type={type} value={prefs[name]} min={type==="number"?0:undefined}
      max={type==="number"?1440:undefined} maxLength={254}
      onChange={event=>change({[name]:event.target.value})}/></label>;

  return <div className="timetable" hidden={!visible}>
    <div className="line timetable-header">
      <h2>Timetable to Calendar</h2>
      <div className="spacer"/>
      {busy ? <button onClick={()=>{ automatic.current=false; cancel(); }}>Cancel timetable</button> :
        <button onClick={close}>{finished ? "Done" : "Discard timetable"}</button>}
    </div>
    {error && <p role="alert">{error}</p>}
    {finished && report ? <Results report={report} save/> :
      <div className="timetable-review">
        {image && <div className="timetable-image">
          <img src={image.url} alt="Timetable screenshot"/>
        </div>}
        <div>
          {busy && <p role="status">{!rows.length ? "Reading the screenshot…" : "Checking the schedule…"}</p>}
          {!busy && !canWrite && <p>{canRead ? "Calendar reads only. Enable writes in Settings to save." : "You can review offline. Connect Google in Settings to check Calendar."}</p>}
          {!busy && chromeMode && canWrite && <p>Chrome stays connected. Choose Check Calendar or Review &amp; save when ready.</p>}
          <fieldset disabled={busy}>
            <legend>Term and destination</legend>
            <div className="timetable-fields">
              {field("Calendar ID or primary","calendar","text")}
              <label>Time zone<select value={prefs.zone} onChange={e=>change({zone:e.target.value})}>
                <option value="">Choose a time zone</option>
                {zones.map(z=><option key={z}>{z}</option>)}
              </select></label>
              {field("Term start","start","date")}
              {field("Term end (inclusive)","end","date")}
              <label>Schedule<select value={prefs.pattern} onChange={e=>change({pattern:e.target.value})}>
                <option value="">Choose a pattern</option>
                <option value="weekly">Weekly</option>
                <option value="alternating">Alternating weeks</option>
              </select></label>
              {prefs.pattern==="alternating" && field("Monday of Week A","anchor","date")}
              {field("Reminder (minutes before)","reminder","number")}
            </div>
            <label className="line"><input type="checkbox" checked={prefs.auto} onChange={e=>change({auto:e.target.checked})}/>
              Check Calendar and open approval after a clear drop</label>
            <button onClick={savePreferences}>Save preferences</button>
            {saved && <small> Saved on this device</small>}
          </fieldset>
          <fieldset disabled={busy}>
            <legend>Weekly classes</legend>
            {rows.map((row,i)=>{
              const time = preview?.rows[i];
              const missing = !row.subject.trim() || !row.day || !row.start || !row.end || !row.week ||
                row.end<=row.start || (prefs.pattern==="weekly" && row.week!=="every");
              return <section className="timetable-row" key={i} data-uncertain={row.uncertain || missing}>
                <div className="timetable-fields">
                  <label>Subject<input aria-label={"Subject "+(i+1)} maxLength={120} value={row.subject}
                    onChange={e=>edit(i,{subject:e.target.value})}/></label>
                  <label>Day<select value={row.day ?? ""} onChange={e=>edit(i,{day:Number(e.target.value)||null})}>
                    <option value="">Choose a day</option>
                    {days.map((day,n)=><option key={day} value={n+1}>{day}</option>)}
                  </select></label>
                  <label>Start<input type="time" value={row.start} onChange={e=>edit(i,{start:e.target.value})}/></label>
                  <label>End<input type="time" value={row.end} onChange={e=>edit(i,{end:e.target.value})}/></label>
                  <label>Room (optional)<input maxLength={100} value={row.room ?? ""} onChange={e=>edit(i,{room:e.target.value||null})}/></label>
                  <label>Repeats<select value={row.week ?? ""} onChange={e=>edit(i,{week:e.target.value||null})}>
                    <option value="">Choose weeks</option>
                    <option value="every">Every week</option>
                    <option value="a">Week A</option><option value="b">Week B</option>
                  </select></label>
                  <label>Reminder (minutes)<input type="number" min="0" max="1440" placeholder={prefs.reminder}
                    value={row.reminder ?? ""} onChange={e=>edit(i,{reminder:e.target.value===""?null:Number(e.target.value)})}/></label>
                  <label>Exclude a date<input type="date" value="" min={prefs.start} max={prefs.end}
                    onChange={e=>{if(e.target.value && !row.exclusions.includes(e.target.value))
                      edit(i,{exclusions:[...row.exclusions,e.target.value]});}}/></label>
                </div>
                <div className="line">
                  {row.exclusions.map(date=><button key={date} onClick={()=>edit(i,{exclusions:row.exclusions.filter(d=>d!==date)})}>{date} ×</button>)}
                  {row.uncertain && <button disabled={missing} onClick={()=>edit(i,{uncertain:false})}>Confirm uncertain class</button>}
                  {missing && <small>Check the missing or incompatible fields.</small>}
                  <div className="spacer"/>
                  <button aria-label={"Remove class "+(i+1)} onClick={()=>{invalidate();setRows(rows.filter((_,j)=>j!==i));}}><Trash2/></button>
                </div>
                <ClassInterval row={row} zone={prefs.zone} finding={report?.row_findings?.[i]}/>
                {edited===i && <small role="status" className="class-edited">Edited locally</small>}
                {time && <p>{time.count} meetings · {time.first} – {time.last} · First reminder {time.reminder_at} ({prefs.zone})</p>}
              </section>;
            })}
            <button disabled={rows.length>=20} onClick={()=>{invalidate();setRows([...rows,empty]);}}>Add class</button>
          </fieldset>
          {preview && <h3>{rows.length} {rows.length===1 ? "class" : "classes"} · {preview.count} {preview.count===1 ? "occurrence":"occurrences"}</h3>}
          {report && <Results report={report} save={false}/>}
          <div className="line timetable-actions">
            <button disabled={!complete||busy} onClick={()=>{setError("");request({action:"preview",sheet:details});}}>Check schedule</button>
            <button disabled={!preview||busy||!canRead} onClick={()=>{setError("");request({action:"calendar",sheet:details,save:false});}}>Check Calendar</button>
            <button className="primary" disabled={!preview||busy||!canWrite} onClick={()=>{setError("");request({action:"calendar",sheet:details,save:true});}}>Review &amp; save</button>
            {!canWrite && <button disabled={busy} onClick={settings}>Google settings</button>}
          </div>
        </div>
      </div>}
  </div>;
}
