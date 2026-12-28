import { useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Mic, MicOff, Square } from "lucide-react";
import "./Dictation.css";

export type DictationStage = "connecting" | "listening" | "processing";
export type DictationHandle = {
  hold: (gesture: number) => void;
  release: (gesture: number, finish: boolean) => void;
  cancel: () => void;
};
type Session = {
  id: string; gesture?: number; timeout: number; ready?: boolean; finished?: boolean;
  off?: () => void; partial: string;
};
type Update = {id:string; state:DictationStage; level?:number} | {id:string; state:"partial"; text:string};
type Props = {
  ref?: Ref<DictationHandle>;
  level?: { current: number };
  disabled?: boolean;
  startLabel?: string;
  target?: "ink" | "quick";
  beforeStart?: () => Promise<boolean>;
  onPartial?: (text: string) => void;
  onDraft: (text: string) => void;
  onState?: (active: boolean) => void;
  onStage?: (stage: DictationStage | undefined) => void;
  onError: (message: string) => void;
};

export function Dictation({
  ref, level, disabled, target="ink", startLabel="Dictate with Gemini Live", beforeStart, onPartial, onDraft, onState, onStage, onError,
}: Props) {
  const current = useRef<Session | null>(null);
  const [stage, setStage] = useState<DictationStage>();
  useLayoutEffect(() => { onStage?.(stage); }, [onStage, stage]);
  function end(cancel: boolean) {
    const session = current.current;
    if (!session) return;
    current.current = null;
    if (level) level.current = 0;
    window.clearTimeout(session.timeout);
    session.off?.();
    if (session.partial) onPartial?.("");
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

  useImperativeHandle(ref, () => ({
    hold: gesture => void start(gesture),
    release(gesture, complete) {
      const session = current.current;
      if (session?.gesture !== gesture || session.finished) return;
      if (complete && stage === "listening") void finish();
      else end(true);
    },
    cancel: () => end(true),
  }));

  async function start(gesture?: number) {
    if (disabled || current.current || document.hidden) return;
    const id = crypto.randomUUID();
    const session: Session = { id, gesture, partial:"", timeout: window.setTimeout(()=>{
      if (current.current!==session) return;
      end(true);
      onError("Dictation timed out. Your draft is unchanged.");
    }, beforeStart ? 105_000 : 85_000) };
    current.current = session;
    onError("");
    onState?.(true);
    setStage("connecting");
    try {
      // Signal the Pilot latch before registering a listener or asking for audio.
      // A release, edit or blur while the previous call retires cancels this exact hold.
      if (beforeStart && !await beforeStart()) return;
      if (current.current!==session || document.hidden) return;
      const off = await listen<Update>(target==="quick"?"quick-dictation-state":"dictation-state", ({payload})=>{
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
        } else if (payload.state==="partial") {
          if (!session.ready || !onPartial || typeof payload.text!=="string" ||
              payload.text.length>4096 || payload.text.length<=session.partial.length ||
              !payload.text.startsWith(session.partial)) return;
          session.partial=payload.text;
          onPartial(payload.text);
        } else if (session.ready) {
          if (level && !session.finished && payload.state === "listening" && Number.isFinite(payload.level)) {
            level.current = payload.level!;
          }
          setStage(s=>s==="processing" ? s : payload.state);
        }
      }, {target});
      if (current.current!==session || document.hidden) { off(); return; }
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
    if (level) level.current = 0;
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

  if (!stage) return <button type="button" className="dictate" disabled={disabled} onClick={()=>void start()}
    aria-label={startLabel} title="Send microphone audio to Gemini Live for up to 30 seconds. Review the draft before sending.">
    <Mic/><span>Gemini</span>
  </button>;
  return <span className="dictation" role="status">
    {stage==="listening"
      ? <button type="button" className="dictate" title="Listening · Finish dictation" aria-label="Finish dictation" onClick={finish}><Square/>Listening</button>
      : stage==="connecting" ? "Connecting…" : "Transcribing…"}
    <button type="button" title="Cancel dictation" aria-label="Cancel dictation" onClick={()=>end(true)}><MicOff/></button>
  </span>;
}
