import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Volume2, VolumeX } from "lucide-react";

// Local playback only. A selected voice may disappear while the WebView is open.
export function useNarration(line:string, playing:boolean, onEnd?:()=>void, revision=0) {
  const [voice,setVoice]=useState<SpeechSynthesisVoice>();
  const [enabled,setEnabled]=useState(false);
  const [visible,setVisible]=useState(!document.hidden);
  const utterance=useRef<SpeechSynthesisUtterance | null>(null);
  const end=useRef(onEnd);
  useEffect(()=>{end.current=onEnd;},[onEnd]);
  useEffect(()=>{
    const speech=window.speechSynthesis;
    const visibility=()=>setVisible(!document.hidden);
    document.addEventListener("visibilitychange",visibility);
    function update(){
      setVoice(speech?.getVoices().find(v=>v.localService && v.lang.startsWith("en")));
    }
    update();
    speech?.addEventListener("voiceschanged",update);
    return ()=>{
      speech?.removeEventListener("voiceschanged",update);
      document.removeEventListener("visibilitychange",visibility);
    };
  },[]);
  const read=enabled && !!voice;
  useEffect(()=>{
    function stop(){
      if(!utterance.current) return;
      utterance.current.onend=utterance.current.onerror=null;
      utterance.current=null;
      window.speechSynthesis.cancel();
    }
    window.addEventListener("pagehide",stop);
    return ()=>{window.removeEventListener("pagehide",stop);stop();};
  },[line,voice,read,revision]);
  useEffect(()=>{
    if(!read || !voice || !line) return;
    const speech=window.speechSynthesis;
    if(!playing || !visible) {
      if(utterance.current) speech.pause();
      return;
    }
    if(utterance.current) {speech.resume();return;}
    const u=new SpeechSynthesisUtterance(line);
    u.voice=voice;
    u.onend=()=>{
      if(utterance.current!==u) return;
      utterance.current=null;
      end.current?.();
    };
    u.onerror=()=>{if(utterance.current===u) setEnabled(false);};
    utterance.current=u;
    // Some WebView2 versions keep the synthesizer paused after cancellation.
    if(speech.paused) speech.resume();
    speech.speak(u);
  },[playing,visible,voice,line,read,revision]);
  const button=(start?:()=>void)=>voice && <button aria-pressed={read} title="Read aloud using a local English voice"
    onClick={()=>{if(!read) start?.();setEnabled(!read);}}>
    {read?<Volume2/>:<VolumeX/>}Read aloud</button>;
  return {read,button,visible,stop:()=>setEnabled(false)};
}

type Choice = [string,string];
const regular:Choice[]=[["Explain selection","Explain in simpler terms"],["Diagram","Draw a diagram for this topic"],["Quiz","Quiz me on this topic"],["Mind map","Make a mind map of this topic"]];
const review:Choice[]=[["Explain mistakes","Explain what I got wrong"],["Retry weak areas","Quiz me again on my weak areas"],["Map missed topics","Make a mind map of what I got wrong"]];

export function FollowUp({topic,missed=false}:{topic:string;missed?:boolean}) {
  const [status,setStatus]=useState("");
  const pending=useRef(false);
  async function draft(request:string) {
    if(pending.current) return;
    pending.current=true;
    setStatus("Preparing…");
    const subject=topic.replace(/[<>*`\u202a-\u202e\u2066-\u2069]/g," ").replace(/\s+/g," ").trim();
    try {
      await invoke("lesson_draft",{text:((request+". Lesson context — "+subject).match(/.{1,1200}/u)?.[0] ?? request)});
      setStatus("Review your draft in chat.");
    } catch {setStatus("Couldn’t open the draft. Check the main window.");}
    finally {pending.current=false;}
  }
  return <div className="lesson-follow">
    {(missed?review:regular).map(([name,request])=><button key={name} disabled={pending.current}
      title="Prepare an editable follow-up in chat" onClick={()=>void draft(request)}>{name}</button>)}
    {status && <small role="status">{status}</small>}
  </div>;
}
