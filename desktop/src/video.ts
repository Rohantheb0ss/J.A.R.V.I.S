import { checkAttachmentBatch, type Attachment } from "./attachments";

// Keep the inline request below 100 MB even after base64 and JSON encoding.
export const FULL_VIDEO_LIMIT = 64 * 1024 * 1024;

export function videoPacket(file: File, question: string) {
  const text = new TextEncoder().encode(question);
  if (text.length > 16384 || !file.size || file.size > FULL_VIDEO_LIMIT)
    throw new Error("Choose a clip up to 64 MiB and a question up to 16 KiB.");
  const header = new ArrayBuffer(4);
  new DataView(header).setUint32(0, text.length);
  return new Blob([header, text, file]).arrayBuffer();
}

export function isRecording(file: File) {
  return /^(video\/(mp4|webm))$/i.test(file.type) || /\.(mp4|webm)$/i.test(file.name);
}

export function sampleTimes(duration: number) {
  if (!Number.isFinite(duration) || duration <= 0 || duration > 180)
    throw new Error("Choose a recording up to 3 minutes long with a readable duration.");
  return [0.1, 0.5, 0.9].map(ratio => duration * ratio);
}

export function videoQuestion(draft: string, images: Attachment[]) {
  const times = images.map(img => img.time);
  if (!times.some(Boolean)) return draft;
  if (!times.every(Boolean)) throw new Error("Send video frames separately from other images.");
  return (draft.trim() || "Explain what is happening in this recording.") +
    "\n\nSelected still frames in order at " + times.join(", ") +
    ". Only these samples are available. No audio. Separate visible evidence from inferred motion and events between frames.";
}

function waitFor(video: HTMLVideoElement, event: "loadedmetadata" | "seeked", signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    function cleanup() {
      clearTimeout(timer);
      video.removeEventListener(event, ready);
      video.removeEventListener("error", fail);
      signal.removeEventListener("abort", cancel);
    }
    function ready() { cleanup(); resolve(); }
    function fail() { cleanup(); reject(new Error("Could not decode this recording. Try a short MP4 (H.264) or WebM.")); }
    function cancel() { cleanup(); reject(signal.reason); }
    const timer = setTimeout(fail, 8000);
    video.addEventListener(event, ready);
    video.addEventListener("error", fail);
    signal.addEventListener("abort", cancel);
    if (signal.aborted) cancel();
  });
}

export async function extractFrames(file: File, signal: AbortSignal): Promise<Attachment[]> {
  if (!file.size || file.size > 128 * 1024 * 1024)
    throw new Error("Choose a nonempty recording up to 128 MiB.");
  signal.throwIfAborted();
  const video = document.createElement("video");
  const canvas = document.createElement("canvas");
  const url = URL.createObjectURL(file);
  try {
    video.muted = true;
    video.preload = "auto";
    const metadata = waitFor(video, "loadedmetadata", signal);
    video.src = url;
    await metadata;
    const { videoWidth: w, videoHeight: h } = video;
    if (!w || !h || Math.max(w,h) > 4096 || w*h > 8847360)
      throw new Error("Choose a video up to 4096 × 2160 pixels.");
    // MediaRecorder WebM files may not declare a duration until the first seek.
    if (video.duration === Infinity) {
      const end = waitFor(video, "seeked", signal);
      video.currentTime = 181;
      await end;
    }
    const scale = Math.min(1, 1280 / Math.max(w,h));
    canvas.width = Math.max(1,Math.round(w*scale));
    canvas.height = Math.max(1,Math.round(h*scale));
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Video preview is unavailable on this device.");
    const frames: Attachment[] = [];
    for (const seconds of sampleTimes(video.duration)) {
      signal.throwIfAborted();
      const ready = waitFor(video, "seeked", signal);
      video.currentTime = seconds;
      await ready;
      signal.throwIfAborted();
      if (video.readyState < 2 || Math.abs(video.currentTime - seconds) > 0.2)
        throw new Error("This recording cannot be sampled reliably. Try another export.");
      context.drawImage(video, 0, 0, canvas.width, canvas.height);
      const frame = canvas.toDataURL("image/jpeg", 0.86);
      if (!frame.startsWith("data:image/jpeg;base64,")) throw new Error("Unable to prepare this video frame.");
      const time = seconds.toFixed(2) + "s";
      frames.push({ name: "Video frame at " + time, time, url: frame, size: Math.ceil((frame.length-23)*3/4), transient:true });
    }
    checkAttachmentBatch(frames);
    return frames;
  } finally {
    video.removeAttribute("src");
    video.load();
    URL.revokeObjectURL(url);
    canvas.width = canvas.height = 0;
  }
}
