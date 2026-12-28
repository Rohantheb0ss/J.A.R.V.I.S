import { useEffect, useRef, useState } from "react";
import { FULL_VIDEO_LIMIT } from "./video";
import { X } from "lucide-react";
import type { Attachment } from "./attachments";
import "./VideoDraft.css";

type Props = {
  file?: File;
  full: boolean;
  available: boolean;
  disabled: boolean;
  onFull: (full: boolean) => void;
  configure: () => void;
  send: () => void;
  frames: Attachment[];
  model: string;
  remove: (index: number) => void;
  clear: () => void;
};

function OriginalClip({file}: {file: File}) {
  const player = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const video = player.current!;
    const url = URL.createObjectURL(file);
    video.src = url;
    return () => {
      video.removeAttribute("src");
      URL.revokeObjectURL(url);
    };
  }, [file]);
  return <video ref={player} controls preload="metadata" aria-label="Review original recording" />;
}

export function VideoDraft({ frames, model, remove, clear, file, full, available, disabled, onFull, configure, send }: Props) {
  const preview = useRef<HTMLDialogElement>(null);
  const [index, select] = useState(0);
  const frame = frames[index] ?? frames[0];
  if (full && file) return <div className="attachment-draft video-draft full-recording">
    <OriginalClip file={file}/>
    <div>
      <strong>Video + audio · Gemini 3.8 Flash</strong>
      <small>Send the entire file ({file.size < 1048576 ? Math.ceil(file.size / 1024) + " KiB" : (file.size / 1048576).toFixed(1) + " MiB"}), including sound and metadata, and your question to Google. Gemini samples 2 frames/s. API charges may apply.</small>
      <div className="frame-row">
        {available ? <button type="button" className="send-video" onClick={send} disabled={disabled}>Send video + audio to Gemini</button>
          : <button type="button" onClick={configure}>Set up Gemini</button>}
        <button type="button" disabled={disabled} onClick={()=>onFull(false)}>Frames only</button>
        <button type="button" disabled={disabled} onClick={clear}>Discard</button>
      </div>
    </div>
  </div>;
  return <div className="attachment-draft video-draft">
    <div className="frame-row">
      {frames.map((image, i) => <div key={image.time} className="video-frame">
        <button type="button" aria-label={"Enlarge frame at " + image.time}
          onClick={() => { select(i); preview.current?.showModal(); }}>
          <img src={image.url} alt={image.name}/><span>{image.time}</span>
        </button>
        <button type="button" aria-label={"Exclude frame at " + image.time}
          onClick={() => remove(i)}><X size={14}/></button>
      </div>)}
      {file && file.size <= FULL_VIDEO_LIMIT &&
        <button type="button" disabled={disabled} onClick={()=>onFull(true)}>Full video + audio</button>}
      <button type="button" onClick={clear}>Discard</button>
    </div>
    {file && file.size > FULL_VIDEO_LIMIT && <small>Full video + audio requires a clip up to 64 MiB. Only stills are available for this file.</small>}
    <small>Click a frame to review. Sending shares only the selected stills with ChatGPT ({model}). Video and audio stay local.</small>
    <dialog ref={preview} aria-label="Review frame">
      <img src={frame.url} alt={frame.name}/>
      <div className="frame-row">
        <span>{frame.time}</span>
        <button type="button" onClick={()=>{preview.current?.close();remove(index);}}>Exclude frame</button>
        <button type="button" onClick={()=>preview.current?.close()}>Done</button>
      </div>
    </dialog>
  </div>;
}
