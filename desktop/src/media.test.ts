import { expect, it, vi } from "vitest";
import type { Diagram } from "./Diagram";
import lessons from "./lessons.json";
import { clip, modelFile, readModel, still } from "./media";
import { extractFrames, isRecording, sampleTimes, videoPacket, videoQuestion } from "./video";

it("transfers every original byte with a UTF-8 question and no filename", async () => {
  const data = new Uint8Array([0, 10, 128, 255, 27, 18, 72, 0]);
  const file = new File([data], "private.mp4");
  const question = "What does this mean? مرحبا";
  const packet = await videoPacket(file, question);
  const size = new DataView(packet).getUint32(0);
  expect(new TextDecoder().decode(packet.slice(4, 4+size))).toBe(question);
  expect(new Uint8Array(packet.slice(4+size))).toEqual(data);
  expect(() => videoPacket(file, "λ".repeat(8193))).toThrow("16 KiB");
  Object.defineProperty(file, "size", { value: 64 * 1024 * 1024 + 1 });
  expect(() => videoPacket(file, "")).toThrow("64 MiB");
});

it("bounds the recording before decoding and selects three ordered samples", async () => {
  expect(sampleTimes(180)).toEqual([18, 90, 162]);
  for (const length of [0, -1, 181, Infinity, NaN]) expect(() => sampleTimes(length)).toThrow();
  const file = new File(["data"], "sample.MP4");
  expect(isRecording(file)).toBe(true);
  expect(isRecording(new File([], "image.jpg"))).toBe(false);
  await expect(extractFrames(file, AbortSignal.abort())).rejects.toMatchObject({ name: "AbortError" });
  Object.defineProperty(file, "size", { value: 128 * 1024 * 1024 + 1 });
  await expect(extractFrames(file, new AbortController().signal)).rejects.toThrow("128 MiB");
});

it("keeps ordinary image questions intact and labels partial observations", () => {
  const image = { name: "private.png", size: 10, url: "private" };
  expect(videoQuestion("Explain", [image])).toBe("Explain");
  const frame = { ...image, time: "5.50s" };
  const question = videoQuestion("", [frame]);
  expect(question).toContain("5.50s");
  expect(question).toContain("No audio");
  expect(question).not.toContain("private");
  expect(() => videoQuestion("Explain", [image, frame])).toThrow("separately");
});

it("round trips all model stages and rejects unsupported or oversized files", async () => {
  const model = lessons[0] as Diagram;
  const file = new File([modelFile(model)], "model.json");
  expect(await readModel(file)).toEqual(model);
  await expect(readModel(new File(["{}"], "other.json"))).rejects.toThrow("3D model");
  await expect(readModel(new File(["x".repeat(131073)], "large.json"))).rejects.toThrow("128 KiB");
  expect(() => modelFile({ ...model, title: "x".repeat(131073) })).toThrow("too large");
});

it("renders the current view before capturing PNG and rejects empty pixels", async () => {
  const render = vi.fn();
  const canvas = { toBlob(done: BlobCallback, type: string) {
    expect(render).toHaveBeenCalledOnce();
    expect(type).toBe("image/png");
    done(null);
  } } as HTMLCanvasElement;
  await expect(still(canvas, render)).rejects.toThrow("No image");
});

it("releases the canvas track immediately when the owner cancels", async () => {
  const stop = vi.fn();
  const captureStream = vi.fn(() => ({ getTracks: () => [{ stop }] }));
  const canvas = Object.assign(new EventTarget(), { captureStream }) as unknown as HTMLCanvasElement;
  const cancel = new AbortController();
  class Recorder {
    static isTypeSupported() { return true; }
    state = "recording";
    start() {}
    stop() { this.state = "inactive"; }
  }
  vi.stubGlobal("window", { MediaRecorder: Recorder });
  vi.stubGlobal("MediaRecorder", Recorder);
  vi.stubGlobal("document", new EventTarget());
  try {
    const recording = clip(canvas, cancel.signal);
    cancel.abort();
    await expect(recording).rejects.toThrow("Recording stopped");
    expect(captureStream).toHaveBeenCalledWith(24);
    expect(stop).toHaveBeenCalledOnce();
  } finally {
    vi.unstubAllGlobals();
  }
});
