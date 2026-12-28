import type { Diagram } from "./Diagram";

const MODEL_LIMIT = 128 * 1024;
const CLIP_LIMIT = 8 * 1024 * 1024;

export function modelFile(diagram: Diagram) {
  const file = new Blob([JSON.stringify(diagram)], {type:"application/json"});
  if (file.size > MODEL_LIMIT) throw new Error("This model is too large to save.");
  return file;
}

// The main window passes this to show_diagram. Rust still validates every
// field and coordinate before the viewer can receive it.
export async function readModel(file: File): Promise<Diagram> {
  if (!file.size || file.size > MODEL_LIMIT) throw new Error("Choose a J.A.R.V.I.S. model up to 128 KiB.");
  const data = JSON.parse(await file.text());
  if (data?.layout !== "model") throw new Error("Expected a 3D model.");
  return data;
}

export function still(canvas: HTMLCanvasElement, render: () => void): Promise<Blob> {
  return new Promise((resolve,reject) => {
    // Read in the same frame. The WebGL drawing buffer is cleared on presentation.
    render();
    canvas.toBlob(blob => blob?.size ? resolve(blob) : reject(new Error("No image available.")), "image/png");
  });
}

export function clip(canvas: HTMLCanvasElement, signal: AbortSignal): Promise<Blob> {
  return new Promise((resolve,reject) => {
    signal.throwIfAborted();
    if (!canvas.captureStream || !window.MediaRecorder || !MediaRecorder.isTypeSupported("video/webm"))
      throw new Error("WebM recording is unavailable.");
    const stream = canvas.captureStream(24);
    const chunks: Blob[] = [];
    let recorder: MediaRecorder | undefined;
    let timer: ReturnType<typeof setTimeout>;
    let bytes = 0;
    let finished = false;
    let stopping = false;
    function finish(saved = false) {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      signal.removeEventListener("abort", cancel);
      document.removeEventListener("visibilitychange", cancel);
      canvas.removeEventListener("webglcontextlost", cancel);
      if (recorder?.state === "recording") recorder.stop();
      stream.getTracks().forEach(track => track.stop());
      if (saved && bytes > 0 && bytes <= CLIP_LIMIT)
        resolve(new Blob(chunks, {type:"video/webm"}));
      else reject(new Error("Recording stopped. Keep the model visible and try again."));
    }
    function cancel() { finish(); }
    try {
      recorder = new MediaRecorder(stream, {mimeType:"video/webm",videoBitsPerSecond:3_000_000});
      recorder.ondataavailable = ({data}) => {
        if (finished) return;
        bytes += data.size;
        if (bytes > CLIP_LIMIT) finish();
        else chunks.push(data);
      };
      recorder.onerror = cancel;
      recorder.onstop = () => finish(stopping);
      signal.addEventListener("abort", cancel);
      document.addEventListener("visibilitychange", cancel);
      canvas.addEventListener("webglcontextlost", cancel);
      recorder.start(500);
      timer = setTimeout(() => {
        if (recorder?.state !== "recording") return finish();
        stopping = true;
        recorder.stop();
        timer = setTimeout(cancel, 3000);
      }, 6000);
    } catch { finish(); }
  });
}
