import { useState } from "react";
import { Schedules, type Editor } from "./Schedules";

export type ToolData = {
  profiles: { number: number; active: boolean; label: string }[] | null;
  grants: { grant_id: string; capability: string; duration: string; scope: string }[];
  checkpoint: null | { id?: string; plan?: string | object; state: string; resumable?: boolean; requires_folder?: boolean; verified_steps?: number; total_steps?: number };
  notifications: boolean;
  memory: boolean;
  memory_text?: string;
  automation: null | {
    editor?: Editor;
    stopped: boolean; workflows: number; schedules: number; goals: number;
    goal_list: string[]; workflow_list: string[]; schedule_list: string[];
    inbox: { id: number; label: string; detail: string }[];
  };
  message?: string;
  error?: string;
};

type Props = {
  data?: ToolData;
  busy: boolean;
  pairing?:boolean;
  productivity?:boolean;
  children?:React.ReactNode;
  request: (request: Record<string, unknown>) => void;
};

export function Toolbox({ data, busy, request, pairing, productivity, children }: Props) {
  const [path, setPath] = useState("");
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(0);
  const loadMemory = (next: number, query: string) => {
    setPage(next);
    request({ action: "memory", page: next, search: query });
  };
  const [discard, setDiscard] = useState("");
  const checkpoint = data?.checkpoint;
  const needsFolder=checkpoint?.requires_folder || checkpoint?.plan==="folder";
  const automation = data?.automation;
  const refresh = () => request({ action: "status" });
  return (
    <section className="tool-page">
      <div className="line">
        <h2>Connections</h2>
        <button disabled={busy} onClick={refresh}>Refresh</button>
      </div>
      {busy && <small role="status">Finish or cancel the current task or pairing before changing tools.</small>}
      {data?.error && <p role="alert" className="error">{data.error}</p>}
      {data?.message && <p role="status">{data.message}</p>}
      {children}
      {data && <>
        <h3 id="profiles">ChatGPT profiles</h3>
        <p>Changing profiles or signing in starts a new conversation and clears the current draft.</p>
        {data.profiles === null && <p>Could not open the protected profile store.</p>}
        {data.profiles?.length === 0 && <p>Signed out</p>}
        {data.profiles?.map(profile => (
          <div className="line" key={profile.number}>
            <p>{profile.label}</p>
            {profile.active ? <small>Active</small> :
              <button disabled={busy} onClick={() => request({ action: "select", number: profile.number })}>
                Select
              </button>}
          </div>
        ))}
        <div className="skill-actions">
          <button disabled={busy} onClick={() => request({ action: "login", new: false })}>
            {data.profiles?.length ? "Reconnect ChatGPT" : "Connect ChatGPT"}
          </button>
          <button disabled={busy} onClick={() => request({ action: "login", new: true })}>Add profile</button>
        </div>
        <h3 id="permissions">Runtime permissions</h3>
        {data.grants.length === 0 && <p>No active grants</p>}
        {data.grants.map(grant => (
          <div className="line" key={grant.grant_id}>
            <p>{grant.capability} · {grant.scope} · {grant.duration}</p>
            <button onClick={() => request({ action: "revoke", id: grant.grant_id })}>Revoke</button>
          </div>
        ))}
        <h3 id="checkpoint">Worker checkpoint</h3>
        {checkpoint?.resumable && <p>{pairing?"Finish pairing to resume. ":""}Review the saved plan and verified count before resuming. Completed observations stay historical. Pending reads require current access.</p>}
        {checkpoint?.plan && typeof checkpoint.plan==="object" && <p>{Object.values(checkpoint.plan).flat().filter(v=>typeof v==="string").map(v=>v.replaceAll("_"," ")).join(" → ")}</p>}
        <p>{checkpoint?.state.replaceAll("_", " ") ?? "No saved checkpoint"}
          {checkpoint?.id && <> · {checkpoint.verified_steps} of {checkpoint.total_steps} steps verified</>}
        </p>
        {checkpoint?.id && <>
          {checkpoint.resumable && needsFolder && (
            <input value={path} onChange={e => setPath(e.target.value)} placeholder="Original folder path" aria-label="Original folder path" />
          )}
          <div className="skill-actions">
            {checkpoint.resumable && <button disabled={busy || pairing || (needsFolder && !path.trim())}
              onClick={() => request({ action: "resume", id: checkpoint.id, path: needsFolder ? path : "" })}>
              Resume
            </button>}
            {discard === checkpoint.id ? <>
              <button disabled={busy} onClick={() => {request({ action: "discard", id: checkpoint.id }); setDiscard("");}}>
                Confirm discard
              </button>
              <button onClick={() => setDiscard("")}>Keep checkpoint</button>
            </> : <button disabled={busy} onClick={() => setDiscard(checkpoint.id!)}>Discard checkpoint</button>}
          </div>
        </>}
        <h3>Windows notifications</h3>
        <div className="skill-actions">
          <button disabled={busy} onClick={() => request({ action: "notify", enabled: !data.notifications })}>
            {data.notifications ? "Turn off task alerts" : "Turn on task alerts"}
          </button>
          <button disabled={busy} onClick={() => request({ action: "test_notification" })}>Send test notification</button>
        </div>
        <h3 id="automation">Automation</h3>
        {automation ? <>
          <p>{automation.stopped ? "Stopped" : "Available"} · {automation.goals} goals · {automation.workflows} workflows · {automation.schedules} schedules</p>
          {!automation.stopped && <button onClick={() => request({ action: "stop_automation" })}>Stop automation</button>}
          {automation.editor && !automation.stopped && (productivity?
            <Schedules editor={automation.editor} busy={busy} send={command=>request({action:"schedules",request:command})}/>:
            <p>Launch with productivity enabled to manage schedules.</p>)}
          {(["goal_list", "workflow_list", "schedule_list"] as const).map((key, i) =>
            key==="schedule_list" && automation.editor && productivity && !automation.stopped ? null :
            automation[key]?.length > 0 && (
              <details key={key}>
                <summary>{["Goals", "Workflows", "Schedules"][i]}</summary>
                {automation[key].map((row, index) => <p key={index}>{row}</p>)}
              </details>
            )
          )}
          {automation.inbox.map(notice => (
            <div className="line" key={notice.id}>
              <p>{notice.label} · {notice.detail}</p>
              <button disabled={busy} onClick={() => request({action:"acknowledge", id:notice.id})}>Acknowledge</button>
            </div>
          ))}
        </> : <p>Automation store unavailable</p>}
        <h3>Memory</h3>
        {data.memory ? <>
          <form onSubmit={event => { event.preventDefault(); loadMemory(0,search); }}>
            <input aria-label="Search memories" maxLength={300} value={search}
              placeholder="Search saved memories" onChange={event => setSearch(event.target.value)} />
            <div className="skill-actions">
              <button disabled={busy}>{search.trim() ? "Search" : "Show memories"}</button>
              <button type="button" disabled={busy} onClick={() => { setSearch(""); loadMemory(0,""); }}>List all</button>
            </div>
          </form>
          {data.memory_text && <p>{data.memory_text}</p>}
          {data.memory_text && !search.trim() && <div className="skill-actions">
            <button disabled={busy || page === 0} onClick={() => loadMemory(page - 1,"")}>Previous</button>
            <button disabled={busy || page >= 999} onClick={() => loadMemory(page + 1,"")}>Next</button>
          </div>}
        </> : <p>Disabled in the current configuration</p>}
        <h3>Worker demonstration</h3>
        <button disabled={busy} onClick={() => request({ action: "demo" })}>Run arithmetic demo</button>
      </>}
    </section>
  );
}
