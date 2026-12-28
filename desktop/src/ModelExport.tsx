import { useEffect, useRef, useState } from "react";
import { Download, X } from "lucide-react";
import type { Diagram } from "./Diagram";
import { clip, modelFile, still } from "./media";
import "./ModelExport.css";

type Props = {
  diagram: Diagram;
  canvas: React.RefObject<HTMLCanvasElement | null>;
  render: () => void;
  playing: boolean;
};

export function ModelExport({diagram, canvas, render, playing}: Props) {
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState("");
  const [error, setError] = useState("");
  const [ready, setReady] = useState<{url:string; name:string}>();
  const job = useRef<AbortController | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);

  useEffect(() => () => job.current?.abort(), []);
  useEffect(() => () => { if (ready) URL.revokeObjectURL(ready.url); }, [ready]);
  useEffect(() => {
    if (!playing && pending === "webm") {
      job.current?.abort();
      setPending("");
      setError("Playback paused. Play the model to record again.");
    }
  }, [playing, pending]);

  function close() {
    job.current?.abort();
    setPending(""); setError(""); setReady(undefined); setOpen(false);
    trigger.current?.focus();
  }

  async function prepare(kind: "png" | "webm" | "json") {
    const surface = canvas.current;
    if (!surface || pending) return;
    const controller = new AbortController();
    job.current = controller;
    setError(""); setPending(kind);
    try {
      const file = kind === "json" ? modelFile(diagram) :
        kind === "png" ? await still(surface, render) : await clip(surface, controller.signal);
      if (!controller.signal.aborted)
        setReady({url:URL.createObjectURL(file), name:"jarvis-model."+kind});
    } catch {
      if (!controller.signal.aborted)
        setError(kind === "webm" ? "Clip unavailable. Keep the model playing and visible." : "Could not prepare this export.");
    } finally {
      if (!controller.signal.aborted) setPending("");
    }
  }

  return <div className="model-export" onKeyDown={e=>{
    if (open && e.key==="Escape") {e.stopPropagation(); close();}
  }}>
    <button ref={trigger} aria-expanded={open} onClick={()=>open?close():setOpen(true)}>
      {open ? <X/> : <Download/>}{open ? "Close" : "Export"}
    </button>
    {open && <div className="export-choices" role="group" aria-label="Export model">
      {pending ? <>
        <span role="status">{pending==="webm" ? "Recording 6 seconds without audio…" : "Preparing…"}</span>
        <button onClick={close}>Cancel</button>
      </> : ready ? <>
        <a download={ready.name} href={ready.url}><Download/>Save {ready.name}</a>
        <button onClick={()=>setReady(undefined)}>Back</button>
      </> : <>
        <button onClick={()=>void prepare("png")}>Current view <span>PNG</span></button>
        <button disabled={!playing} onClick={()=>void prepare("webm")}>{playing?"6s silent clip":"Play to record"} <span>WebM</span></button>
        <button onClick={()=>void prepare("json")}>All stages <span>Model JSON</span></button>
      </>}
      {error && <span role="alert">{error}</span>}
    </div>}
  </div>;
}
