import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Mic, MicOff, Square } from "lucide-react";
import "./Dictation.css";

export type DictationStage = "connecting" | "listening" | "processing";
type Session = { id: string; timeout: number; ready?: boolean; finished?: boolean; off?: () => void };
type Props = {
  disabled?: boolean;
  onDraft: (text: string) => void;
  onState?: (active: boolean) => void;
  onStage?: (stage: DictationStage | undefined) => void;
  onError: (message: string) => void;
};

export function Dictation({ disabled, onDraft, onState, onStage, onError }: Props) {
  const current = useRef<Session | null>(null);
  const [stage, setStage] = useState<DictationStage>();
  useLayoutEffect(() => { onStage?.(stage); }, [onStage, stage]);
  function end(cancel: boolean) {
    const session = current.current;
    if (!session) return;
    current.current = null;
    window.clearTimeout(session.timeout);
    session.off?.();
    if (cancel && session.off)
      void invoke("dictation_control", {id:session.id, finish:false}).catch(()=>{});
    setStage(undefined);
    onState?.(false);
  }
  useLayoutEffect(()=>{
    const hide = () => { if (document.hidden) end(true); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      end(true);
    };
  }, []);

  async function start() {
    if (disabled || current.current || document.hidden) return;
    const id = crypto.randomUUID();
    const session: Session = { id, timeout: window.setTimeout(()=>{
      end(true);
      onError("Dictation timed out. Your draft is unchanged.");
    }, 85_000) };
    current.current = session;
    onError("");
    onState?.(true);
    setStage("connecting");
    try {
      const off = await listen<{id:string; state:DictationStage}>("dictation-state", ({payload})=>{
        if (current.current!==session || payload.id!==id || document.hidden) return;
        if (payload.state==="connecting") {
          // A pending native request can arrive after Cancel. Arm only the still-visible draft.
          if (session.ready) return;
          session.ready=true;
          void invoke("dictation_ready", {id}).catch(()=>{
            if (current.current!==session) return;
            end(true);
            onError("Could not start dictation. Try again.");
          });
        } else if (session.ready) {
          setStage(s=>s==="processing" ? s : payload.state);
        }
      });
      if (current.current!==session) { off(); return; }
      session.off = off;
      const draft = await invoke<string>("dictate", {id});
      if (current.current===session && session.finished && !document.hidden) onDraft(draft);
    } catch (reason) {
      if (current.current===session) onError(typeof reason==="string" ? reason : "Gemini Live dictation unavailable.");
    } finally {
      if (current.current===session) end(false);
    }
  }

  async function finish() {
    const session = current.current;
    if (!session?.ready || stage!=="listening" || session.finished) return;
    session.finished=true;
    setStage("processing");
    try {
      await invoke("dictation_control", {id:session.id, finish:true});
    } catch {
      if (current.current===session) {
        end(true);
        onError("Could not finish recording. Your draft is unchanged.");
      }
    }
  }

  if (!stage) return <button type="button" className="dictate" disabled={disabled} onClick={start}
    aria-label="Dictate with Gemini Live" title="Send microphone audio to Gemini Live for up to 30 seconds. Review the draft before sending.">
    <Mic/><span>Gemini</span>
  </button>;
  return <span className="dictation" role="status">
    {stage==="listening"
      ? <button type="button" className="dictate" title="Listening · Finish dictation" aria-label="Finish dictation" onClick={finish}><Square/>Listening</button>
      : stage==="connecting" ? "Connecting…" : "Transcribing…"}
    <button type="button" title="Cancel dictation" aria-label="Cancel dictation" onClick={()=>end(true)}><MicOff/></button>
  </span>;
}
