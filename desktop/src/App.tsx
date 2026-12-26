import { useEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Home,
  Layers,
  Folder,
  Settings,
  AudioLines,
  ArrowUp,
  Activity,
  Monitor,
  Terminal,
  Mic,
  Square,
  X,
  ChevronRight,
  Copy,
  Minimize2,
  Power,
  History,
  Check,
  GripHorizontal,
  Minus,
  Paperclip,
  BookOpen,
  Wrench,
} from "lucide-react";
import { Orb } from "./Orb";
import { GlassOrb } from "./GlassOrb";
import { Skills, type SkillData } from "./Skills";
import { Timetable, TimetableTarget, type TimetableData } from "./Timetable";
import { Toolbox, type ToolData } from "./Toolbox";
import { Sidebar, SidebarBody, SidebarLink } from "@/components/ui/sidebar";
import { ResponseMarkdown } from "./Markdown";
import {
  EffectCanvas,
  EffectsPage,
  type BackgroundEffect,
} from "./ExperimentalEffects";
import {
  checkAttachmentBatch,
  readAttachments,
  type Attachment,
} from "./attachments";

type Page = "Home" | "Tasks" | "Files" | "Skills" | "Tools" | "Settings" | "Effects" | "Timetable";
type CalendarStatus = { message: string; action: string | null; reads?: boolean; writes?: boolean };
type Setup = {
  kind: "ready";
  model: string;
  effort: string;
  details: boolean;
  folders: boolean;
  calendar?: CalendarStatus;
  gemini_configured?: boolean;
  gemini_saved?: boolean;
};
type Task = {
  kind: "task";
  objective?: string | null;
  id: string;
  state: string;
  steps: { tool: string; label: string; historical: boolean; state: string }[];
  result?: string;
  error?: string;
};
type Approval = {
  id: string;
  seconds: number;
} & (
  | { kind: "permission"; path: string }
  | { kind: "google_approval"; preview: string; write: boolean }
);
type Log = { kind: "activity"; area: string; text: string };
export type Update =
  | Setup
  | Task
  | Approval
  | Log
  | { kind: "voice"; state: string }
  | { kind: "voice_error"; message: string }
  | { kind: "gemini_configured"; configured: boolean; saved: boolean }
  | { kind: "busy"; active: boolean }
  | { kind: "calendar"; calendar: CalendarStatus; connecting: boolean; error: string | null }
  | { kind: "google_waiting"; seconds: number }
  | { kind: "delta"; text: string }
  | { kind: "answer"; text: string; usage: string }
  | { kind: "error"; message: string }
  | { kind: "skills"; data: SkillData }
  | { kind: "timetable"; data: TimetableData }
  | { kind: "calendar_reads"; session: boolean }
  | { kind: "profile_changed" }
  | { kind: "toolbox"; data: Partial<ToolData> }
  | { kind: "dismiss" };
const pages = [
  ["Home", Home],
  ["Tasks", Layers],
  ["Files", Folder],
  ["Skills", BookOpen],
  ["Tools", Wrench],
  ["Settings", Settings],
] as const;
const themes = ["Violet / Lime", "Blue / Tangerine", "Purple / Solar"];
const active = (t: Task) =>
  ["queued", "running", "awaiting_approval", "cancelling"].includes(t.state);
const displayKey = "display.liquid-glass";
const initial = {
  liquidGlass: true,
  particles: false,
  appBackground: "ascii" as BackgroundEffect,
  theme: 0,
  reduced: false,
  density: 6500,
  pin: false,
  position: null as number[] | null,
};
function preferences() {
  try {
    const p = JSON.parse(localStorage.getItem(displayKey) || "{}");
    return {
      ...initial,
      liquidGlass: p.liquidGlass !== false,
      particles: p.particles === true,
      appBackground:
        p.appBackground === "rings" || p.appBackground === "waves" || p.appBackground === "off"
          ? (p.appBackground as BackgroundEffect)
          : initial.appBackground,
      theme: [0, 1, 2].includes(p.theme) ? p.theme : 0,
      density: [2500, 6500, 10000].includes(p.density) ? p.density : 6500,
      reduced: p.reduced === true,
      pin: p.pin === true,
      position:
        Array.isArray(p.position) &&
        p.position.length === 2 &&
        p.position.every(Number.isInteger)
          ? p.position
          : null,
    };
  } catch {
    return initial;
  }
}
function GoogleCountdown({ deadline }: { deadline: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const seconds = Math.max(0, Math.ceil((deadline - now) / 1000));
  const remaining = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  return (
    <p>
      Keep this window open and finish consent in the new browser tab.
      {" "}Time remaining <span role="timer">{remaining}</span>.
      {" "}If the browser says 127.0.0.1 refused the connection, cancel and start a new sign-in here.
    </p>
  );
}
function Confirm({
  request,
  decide,
}: {
  request: Approval;
  decide: (allow: boolean) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const used = useRef(false);
  const [left, setLeft] = useState(request.seconds);
  const google = request.kind === "google_approval";
  const title = google
    ? request.write
      ? request.preview.startsWith("Timetable · ") ? "Approve this timetable batch?" : "Confirm exact Google Workspace change"
      : "Allow Google Workspace access?"
    : "Allow folder inspection?";
  function act(allow: boolean) {
    if (!used.current) {
      used.current = true;
      decide(allow);
    }
  }
  useEffect(() => {
    dialog.current?.showModal();
    const end = Date.now() + request.seconds * 1000;
    const timer = setInterval(() => {
      const remaining = Math.max(0, Math.ceil((end - Date.now()) / 1000));
      setLeft(remaining);
      if (!remaining) act(false);
    }, 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <dialog
      ref={dialog}
      className={google ? "approval google-approval" : "approval"}
      aria-labelledby="approval-title"
      onCancel={(e) => {
        e.preventDefault();
        act(false);
      }}
    >
      <h2 id="approval-title">{title}</h2>
      {google ? (
        <code
          dir="ltr"
          tabIndex={0}
          aria-label="Exact Google Workspace preview"
        >
          {request.preview}
        </code>
      ) : (
        <>
          <p>
            Read-only directory metadata for this task. Inspect file names,
            sizes and categories within
          </p>
          <code dir="ltr">{request.path}</code>
          <p>
            Metadata and results may reach the reasoning provider. No file
            contents or changes. The broker may expire this request earlier.
          </p>
        </>
      )}
      <small>Decision window · up to {left}s</small>
      <footer>
        <button autoFocus onClick={() => act(false)}>
          Deny
        </button>
        <button className="primary" onClick={() => act(true)}>
          Approve once
        </button>
      </footer>
    </dialog>
  );
}
export function App() {
  const [prefs, setPrefs] = useState(preferences);
  const [page, setPage] = useState<Page>("Home");
  const [skills, setSkills] = useState<SkillData>();
  const [toolbox, setToolbox] = useState<ToolData>();
  const [setup, setSetup] = useState<Setup>();
  const focusGemini = useRef(false);
  const geminiField = useRef<HTMLInputElement>(null);
  const [connecting, setConnecting] = useState(false);
  const [googleDeadline, setGoogleDeadline] = useState<number>();
  const [googleError, setGoogleError] = useState<string | null>(null);
  const [logs, setLogs] = useState<Log[]>([]);
  const [filter, setFilter] = useState("all");
  const [consoleOpen, setConsole] = useState(false);
  const [busy, setBusy] = useState(false);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [draft, setDraft] = useState("");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [timetable, setTimetable] = useState<Attachment>();
  const [sessionReads,setSessionReads] = useState(false);
  const [timetableData, setTimetableData] = useState<TimetableData>();
  const [loadingImages, setLoadingImages] = useState(false);
  const readingImages = useRef(false);
  const picker = useRef<HTMLInputElement>(null);
  const [folder, setFolder] = useState("");
  const [messages, setMessages] = useState<
    { from: string; text: string; usage?: string; images?: Attachment[] }[]
  >([]);
  const [stream, setStream] = useState("");
  const [approval, setApproval] = useState<Approval>();
  const [problem, setProblem] = useState("");
  const [voice, setVoice] = useState("off");
  const [mini, setMini] = useState(false);
  const miniRef = useRef(false);
  const [closing, setClosing] = useState(false);
  useEffect(() => {
    if (closing && approval) {
      void send("decide", { id: approval.id, allow: false });
      setApproval(undefined);
    }
  }, [closing, approval]);
  const [copied, setCopied] = useState("");
  const bottom = useRef<HTMLDivElement>(null);
  const running = tasks.some(active);
  const talking = voice !== "off";
  const phase = problem
    ? "error"
    : talking
      ? voice
      : running
        ? "executing"
        : busy
          ? "thinking"
          : "idle";
  const orb = prefs.particles ? (
    <Orb
      key={prefs.theme}
      phase={phase}
      reduced={prefs.reduced}
      density={prefs.density}
    />
  ) : (
    <GlassOrb phase={phase} reduced={prefs.reduced} quiet={prefs.liquidGlass} />
  );
  function log(area: string, text: string) {
    setLogs((rows) => [...rows.slice(-119), { kind: "activity", area, text }]);
  }
  function fail(message: string) {
    setProblem(message);
    log("error", message);
  }
  function send(kind: string, fields: Record<string, unknown> = {}) {
    return invoke("dispatch", { input: { kind, ...fields } }).catch(() => {
      fail("Backend unavailable. Reopen the desktop assistant.");
      setBusy(false);
    });
  }
  async function layout(mode: string, save = true) {
    try {
      const p = preferences();
      const pos = await invoke<number[]>("layout", {
        mode,
        pin: p.pin,
        position: mode === "orb" ? p.position : null,
      });
      if (mode === "orb" || mode === "expand") {
        miniRef.current = mode === "orb";
        setMini(miniRef.current);
        if (save && mode === "expand")
          setPrefs((cur) => ({ ...cur, position: pos }));
      }
    } catch {
      fail("Window layout unavailable.");
    }
  }
  useEffect(() => {
    localStorage.setItem(displayKey, JSON.stringify(prefs));
  }, [prefs]);
  useEffect(() => {
    if (page === "Settings" && focusGemini.current) {
      geminiField.current?.focus();
      focusGemini.current = false;
    }
  }, [page]);
  useEffect(() => {
    let live = true;
    const listeners = [
      listen<Update>("assistant", ({ payload: e }) => {
        if (!live) return;
        switch (e.kind) {
          case "calendar_reads":
            setSessionReads(e.session);
            break;
          case "timetable":
            setTimetableData(e.data);
            if (e.data.stage === "report" && e.data.save) setTimetable(undefined);
            break;
          case "profile_changed":
            setTimetable(undefined);
            setTimetableData(undefined);
            setPage(current => current === "Timetable" ? "Home" : current);
            setMessages([]);
            setStream("");
            setDraft("");
            setAttachments([]);
            setProblem("");
            break;
          case "skills":
            setSkills(e.data);
            break;
          case "toolbox":
            setToolbox(previous => previous || e.data.grants ? ({ ...previous, ...e.data } as ToolData) : undefined);
            break;
          case "ready":
            setSetup(e);
            break;
          case "calendar":
            setSetup((current) => current && { ...current, calendar: e.calendar });
            setConnecting(e.connecting);
            setGoogleDeadline(undefined);
            setGoogleError(e.error);
            break;
          case "google_waiting":
            setGoogleDeadline(Date.now() + e.seconds * 1000);
            break;
          case "activity":
            log(e.area, e.text);
            break;
          case "voice":
            setVoice(e.state);
            break;
          case "voice_error":
            fail(e.message);
            break;
          case "gemini_configured":
            setSetup((current) => current && {
              ...current,
              gemini_configured: e.configured,
              gemini_saved: e.saved,
            });
            setProblem("");
            break;
          case "error":
            fail(e.message);
            setStream("");
            break;
          case "busy":
            setBusy(e.active);
            break;
          case "task":
            setTasks((rows) =>
              [e, ...rows.filter((t) => t.id !== e.id)].slice(0, 16),
            );
            break;
          case "delta":
            setStream((text) => (text + e.text).slice(-65536));
            break;
          case "answer":
            setMessages((rows) => [
              ...rows.slice(-23),
              { from: "J.A.R.V.I.S.", text: e.text, usage: e.usage },
            ]);
            setStream("");
            break;
          case "permission":
          case "google_approval":
            if (miniRef.current) void layout("expand");
            setApproval(e);
            break;
          case "dismiss":
            setApproval(undefined);
            break;
        }
      }),
      listen("closing", () => {
        if (miniRef.current) void layout("expand");
        setClosing(true);
      }),
    ];
    Promise.all(listeners)
      .then(() => {
        if (live) void send("ready");
      })
      .catch(() => fail("Open this workspace from J.A.R.V.I.S."));
    return () => {
      live = false;
      listeners.forEach((p) => void p.then((f) => f()).catch(() => {}));
    };
  }, []);
  useEffect(() => {
    if (!setup) return;
    const ready = Math.round(performance.now());
    const wait = (ms: number) =>
      new Promise((resolve) => setTimeout(resolve, ms));
    async function profile() {
      if ((await invoke<boolean>("probe", { stats: null })) !== true) return;
      await wait(5000);
      const fps10 = Math.round(
        Number(document.querySelector<HTMLCanvasElement>(".orb canvas")?.dataset.fps || 0) * 10,
      );
      let task = 0;
      const off = await listen<Update>("assistant", ({ payload }) => {
        if (
          payload.kind === "task" &&
          payload.state === "completed" &&
          payload.result
        )
          task = Math.ceil(performance.now() - start);
      });
      const start = performance.now();
      await send("sample");
      await wait(1000);
      off();
      await layout("orb");
      await wait(700);
      const orbWidth = document.querySelector(".compact") ? innerWidth : 0;
      await layout("expand", false);
      await wait(700);
      const width = document.querySelector(".welcome") ? innerWidth : 0;
      await layout("minimize");
      await wait(750);
      await layout("restore");
      await wait(750);
      await invoke("probe", {
        stats: [ready, fps10, orbWidth, width, Number(!document.hidden), task],
      });
      await layout("quit");
    }
    void profile().catch(() => fail("Window test unavailable."));
  }, [setup]);
  useEffect(() => {
    bottom.current?.scrollIntoView?.({ block: "nearest" });
  }, [messages, stream]);
  function requestTimetable(request: Record<string, unknown>) {
    setBusy(true);
    void send("timetable", { request });
  }
  async function dropTimetable(files: File[]) {
    if (!setup || busy || running || closing || approval || readingImages.current) return;
    readingImages.current = true;
    setLoadingImages(true);
    try {
      if (files.length !== 1) throw new Error("Choose one timetable image.");
      checkAttachmentBatch(files);
      const [image] = await readAttachments(files);
      setProblem("");
      setTimetableData(undefined);
      setTimetable(image);
      setPage("Timetable");
      requestTimetable({action:"analyze", image:image.url.split(",")[1]});
    } catch (error) {
      fail(error instanceof Error ? error.message : "Could not read that timetable.");
    } finally {
      readingImages.current = false;
      setLoadingImages(false);
    }
  }
  async function addImages(files: File[]) {
    if (!files.length || busy || readingImages.current) return;
    readingImages.current = true;
    setLoadingImages(true);
    try {
      checkAttachmentBatch([...attachments, ...files]);
      const images = await readAttachments(files);
      setAttachments((current) => [...current, ...images]);
      setProblem("");
    } catch (error) {
      setProblem(
        error instanceof Error
          ? error.message
          : "The image could not be attached.",
      );
    } finally {
      readingImages.current = false;
      setLoadingImages(false);
    }
  }
  function reuseImage(image: Attachment) {
    if (busy || readingImages.current) return;
    try {
      checkAttachmentBatch([...attachments, image]);
      setAttachments([...attachments, image]);
      setProblem("");
    } catch (error) {
      setProblem(
        error instanceof Error
          ? error.message
          : "The image could not be attached.",
      );
    }
  }
  function submit(e: FormEvent) {
    e.preventDefault();
    if (
      (!draft.trim() && !attachments.length) ||
      busy ||
      running ||
      !setup ||
      readingImages.current
    )
      return;
    setProblem("");
    setPage("Tasks");
    setBusy(true);
    setMessages((rows) => {
      const recent = rows.slice(-23);
      const previousImages = recent.reduce(
        (last, row, index) => (row.images?.length ? index : last),
        -1,
      );
      return [
        ...recent.map((row, index) =>
          attachments.length && row.images && index !== previousImages
            ? { ...row, images: undefined }
            : row,
        ),
        {
          from: "You",
          text: draft,
          images: attachments.length ? attachments : undefined,
        },
      ];
    });
    void send(
      "ask",
      attachments.length
        ? {
            text: draft,
            images: attachments.map(({ url }) => url.split(",")[1]),
          }
        : { text: draft },
    );
    setDraft("");
    setAttachments([]);
  }
  function go(next: Page) {
    if (next !== "Settings" && next !== "Timetable") {
      if (page === "Timetable" && busy) return;
      setTimetable(undefined);
      setTimetableData(undefined);
    }
    if (next === "Skills") {
      setSkills(undefined);
      if (!busy && !running) void send("skills", { request: { action: "list" } });
    }
    if (next !== "Tools") setToolbox(undefined);
    if (next === "Tools" && !busy) void send("toolbox", { request: { action: "status" } });
    setPage(next);
    setConsole(false);
  }
  const tools = (
    <button
      title="Activity Console"
      aria-label="Activity Console"
      className={consoleOpen ? "selected" : ""}
      onClick={() => setConsole((v) => !v)}
    >
      <Terminal />
    </button>
  );
  const voicePanel = talking ? (
    <div className="voice">
      <AudioLines />
      {voice}
      <button
        disabled={!["ready", "listening"].includes(voice)}
        onClick={() => void send("talk")}
      >
        {voice === "listening" ? "Finish" : "Talk"}
      </button>
      <button onClick={() => void send("interrupt")}>Interrupt</button>
      <button onClick={() => void send("stop_voice")}>Stop voice</button>
    </div>
  ) : null;
  const status = !setup
    ? "Connecting locally"
    : talking
      ? "Gemini Live · " + voice
      : running
        ? "Worker active"
        : busy
          ? "Thinking"
          : "Ready for a task";
  const background =
    !mini && page !== "Effects" && !approval && !closing
      ? prefs.appBackground
      : "off";
  return (
    <main
      data-theme={prefs.theme}
      data-reduced={prefs.reduced}
      data-liquid={prefs.liquidGlass}
      className={mini ? "compact" : ""}
      onDragOver={(event) => {
        if (event.dataTransfer.types.includes("Files")) event.preventDefault();
      }}
      onDrop={(event) => {
        event.preventDefault();
        if (!mini && !closing && !approval)
          void addImages(Array.from(event.dataTransfer.files));
      }}
    >
      {mini ? (
        <div className="mini">
          <button aria-label="Drag" onMouseDown={() => void layout("drag")}>
            <GripHorizontal />
          </button>
          <button
            aria-label="Expand workspace"
            onClick={() => void layout("expand")}
          >
            {orb}
          </button>
          <button aria-label="Minimize" onClick={() => void layout("minimize")}>
            <Minus />
          </button>
        </div>
      ) : (
        <>
          <Sidebar animate={!prefs.reduced}>
            <SidebarBody quiet={prefs.liquidGlass}>
              <div className="brand">J<span>.</span><span className="brand-name">A.R.V.I.S.</span></div>
              {pages.map(([name, Icon]) => (
                <SidebarLink
                  key={name}
                  label={name}
                  icon={<Icon />}
                  active={page === name || (page === "Effects" && name === "Settings")}
                  disabled={(name === "Files" && !setup?.folders) || (page === "Timetable" && busy)}
                  onClick={() => go(name)}
                />
              ))}
              <SidebarLink label="Exit" icon={<Power />} onClick={() => setClosing(true)} />
            </SidebarBody>
          </Sidebar>
          <section className={background === "off" ? "body" : "body has-experimental-background"}>
            {background !== "off" && (
              <EffectCanvas
                key={background}
                effect={background}
                background
                reduced={prefs.reduced}
                theme={prefs.theme}
              />
            )}
            <header>
              <b>J.A.R.V.I.S.</b>
              <small className="badge">
                <i
                  className={setup ? "connected" : undefined}
                  aria-hidden="true"
                />
                {setup ? "Local session" : "Connecting"}
              </small>
              <div className="spacer" />
              {tools}
              <button
                title="Floating orb"
                aria-label="Floating orb"
                disabled={!!approval}
                onClick={() => void layout("orb")}
              >
                <Minimize2 />
              </button>
            </header>
            <div className={"workspace " + (page === "Home" ? "home" : "")}>
              {page === "Home" ? (
                <>
                  <div className="welcome">
                    {orb}
                    <div>
                      <h1>
                        {!prefs.liquidGlass
                          ? "Local assistant workspace"
                          : setup && phase === "idle"
                            ? "What would you like to do?"
                            : status}
                      </h1>
                      {!prefs.liquidGlass && <p>{status}</p>}
                      <small>
                        {setup && `${setup.model} · ${setup.effort}`}
                      </small>
                    </div>
                  </div>
                  <div className="quick">
                    {!prefs.liquidGlass && <h3>Quick actions</h3>}
                    <div
                      className="cards"
                      role="group"
                      aria-label="Quick actions"
                      onPointerMove={(event) => {
                        const card = (event.target as Element).closest("button");
                        if (card && !prefs.reduced && !prefs.liquidGlass) {
                          card.style.setProperty("--reflection-x", `${event.clientX - card.getBoundingClientRect().left}px`);
                        }
                      }}
                    >
                      <button
                        disabled={!setup?.details || busy || running}
                        title="Requires --allow-system-details"
                        onClick={() => {
                          setProblem("");
                          go("Tasks");
                          void send("system");
                        }}
                      >
                        <Monitor />
                        Analyze system
                      </button>
                      <button
                        disabled={!setup?.folders}
                        title="Requires --allow-system-details and --allow-folder-metadata"
                        onClick={() => go("Files")}
                      >
                        <Folder />
                        Work with files
                      </button>
                      <button onClick={() => go("Tasks")}>
                        <History />
                        Recent tasks
                      </button>
                    </div>
                    <TimetableTarget model={setup?.model || "ChatGPT"} select={dropTimetable}
                      disabled={!setup || busy || running || closing || loadingImages || talking}/>
                  </div>
                </>
              ) : (
                <>
                  {page !== "Timetable" && <aside>
                    {orb}
                    <small>{status}</small>
                  </aside>}
                  <article>
                    {(timetable || timetableData) && <Timetable image={timetable} data={timetableData}
                      visible={page === "Timetable"} busy={busy || running || loadingImages}
                      canRead={!!setup?.calendar?.reads} canWrite={!!setup?.calendar?.writes}
                      request={requestTimetable} cancel={()=>void send("cancel")}
                      close={()=>go("Home")} settings={()=>go("Settings")}/>}
                    {page === "Tasks" && (
                      <>
                        <h2>Workspace</h2>
                        {!tasks.length && !messages.length && !stream && (
                          <p>Start a task or ask a question below.</p>
                        )}
                        {tasks.map((t) => (
                          <section className="task" key={t.id}>
                            <div className="line">
                              <Activity />
                              <strong>{t.objective ?? "Delegated task"}</strong>
                              <small>{t.state}</small>
                            </div>
                            {t.steps.map((s, i) => (
                              <div className="step" key={i} title={s.tool}>
                                <span>{i + 1}</span>
                                {s.label}
                                <small>
                                  {s.historical ? "historical" : s.state}
                                </small>
                              </div>
                            ))}
                            {t.error && <p className="error">{t.error}</p>}
                            {t.result && (
                              <>
                                <p>{t.result}</p>
                                <button
                                  onClick={async () => {
                                    try {
                                      await navigator.clipboard.writeText(
                                        t.result!,
                                      );
                                      setCopied(t.id);
                                    } catch {
                                      fail("Copy unavailable.");
                                    }
                                  }}
                                >
                                  {copied === t.id ? <Check /> : <Copy />}Copy
                                  result
                                </button>
                              </>
                            )}
                          </section>
                        ))}
                        {messages.map((m, i) => (
                          <section className="message" key={i}>
                            <small>{m.from}</small>
                            {m.from === "You" ? (
                              <p>{m.text}</p>
                            ) : (
                              <ResponseMarkdown text={m.text} />
                            )}
                            {!!m.images?.length && (
                              <div className="attachment-strip">
                                {m.images.map((image, index) => (
                                  <button
                                    key={index}
                                    type="button"
                                    disabled={busy || loadingImages}
                                    onClick={() => reuseImage(image)}
                                    title={`Attach ${image.name} again`}
                                  >
                                    <img src={image.url} alt={image.name} />
                                  </button>
                                ))}
                              </div>
                            )}
                            {m.usage && (
                              <details>
                                <summary>Usage</summary>
                                {m.usage}
                              </details>
                            )}
                          </section>
                        ))}
                        {stream && (
                          <section className="message">
                            <small>Draft · streaming</small>
                            <ResponseMarkdown text={stream} draft />
                          </section>
                        )}
                        <div ref={bottom} />
                      </>
                    )}
                    {page === "Files" && (
                      <>
                        <h2>Folder summary</h2>
                        <p>
                          Inspect sizes and categories using local metadata.
                          You’ll review access before scanning.
                        </p>
                        <form
                          onSubmit={(e) => {
                            e.preventDefault();
                            setProblem("");
                            go("Tasks");
                            void send("folder", { path: folder });
                          }}
                        >
                          <input
                            aria-label="Folder path"
                            placeholder="Absolute folder path"
                            value={folder}
                            onChange={(e) => setFolder(e.target.value)}
                          />
                          <button
                            disabled={
                              !folder.trim() ||
                              !setup?.folders ||
                              running ||
                              busy
                            }
                            className="primary"
                          >
                            Review folder <ChevronRight />
                          </button>
                        </form>
                      </>
                    )}
                    {page === "Skills" && (
                      <Skills data={skills} busy={busy || running}
                        request={request => void send("skills", { request })} />
                    )}
                    {page === "Tools" && (
                      <Toolbox data={toolbox} busy={busy || running}
                        request={request => void send("toolbox", { request })} />
                    )}
                    {page === "Effects" && (
                      <EffectsPage
                        back={() => go("Settings")}
                        reduced={prefs.reduced}
                        theme={prefs.theme}
                        background={prefs.appBackground}
                        setBackground={(effect) =>
                          setPrefs((current) => ({
                            ...current,
                            appBackground: effect,
                          }))
                        }
                      />
                    )}
                    {page === "Settings" && (
                      <>
                        <h2>Settings</h2>
                        {timetable && <button disabled={busy} onClick={()=>go("Timetable")}>Return to timetable</button>}
                        <h3>Appearance</h3>
                        {themes.map((label, i) => (
                          <button
                            className="option"
                            key={label}
                            data-theme={i}
                            onClick={() => setPrefs({ ...prefs, theme: i })}
                          >
                            <i />
                            {label}
                            {prefs.theme === i && <Check />}
                          </button>
                        ))}
                        <label>
                          Orb style
                          <select
                            value={prefs.particles ? "particles" : "glass"}
                            onChange={(event) =>
                              setPrefs({ ...prefs, particles: event.target.value === "particles" })
                            }
                          >
                            <option value="glass">Cobalt glass</option>
                            <option value="particles">Particles</option>
                          </select>
                        </label>
                        {prefs.particles && <label>
                          Particle density
                          <select
                            value={prefs.density}
                            onChange={(e) =>
                              setPrefs({ ...prefs, density: +e.target.value })
                            }
                          >
                            <option value="2500">Light</option>
                            <option value="6500">Balanced</option>
                            <option value="10000">High</option>
                          </select>
                        </label>}
                        <label>
                          Reduce motion
                          <input
                            type="checkbox"
                            checked={prefs.reduced}
                            onChange={(e) =>
                              setPrefs({ ...prefs, reduced: e.target.checked })
                            }
                          />
                        </label>
                        <label>
                          Liquid Glass
                          <input
                            type="checkbox"
                            checked={prefs.liquidGlass}
                            onChange={(e) => setPrefs({ ...prefs, liquidGlass: e.target.checked })}
                          />
                        </label>
                        <label>
                          Keep floating orb on top
                          <input
                            type="checkbox"
                            checked={prefs.pin}
                            onChange={(e) =>
                              setPrefs({ ...prefs, pin: e.target.checked })
                            }
                          />
                        </label>
                        <button type="button" onClick={() => go("Effects")}>
                          Experimental Effects
                        </button>
                        <h3>Access & providers</h3>
                        <div className="skill-actions">
                          <button onClick={() => go("Skills")}>Manage skills</button>
                          <button onClick={() => go("Tools")}>Accounts & tools</button>
                        </div>
                        <p>{setup?.model} · {setup?.effort}</p>
                        <section className="gemini-access" aria-labelledby="gemini-heading">
                          <h4 id="gemini-heading">Gemini Live</h4>
                          <p role="status">
                            {setup?.gemini_saved
                              ? "Key saved securely for this Windows account. Use the microphone to start voice."
                              : setup?.gemini_configured
                                ? "API key available. Use the microphone button to start voice."
                                : "Enter a Google AI Studio API key. Save it securely for future launches or use it for this session only."}
                          </p>
                          <form
                            autoComplete="off"
                            onSubmit={(event) => {
                              event.preventDefault();
                              const field = event.currentTarget.elements.namedItem("gemini") as HTMLInputElement;
                              const key = field.value.trim();
                              field.value = "";
                              const remember = (event.nativeEvent as SubmitEvent).submitter?.id === "save-gemini";
                              if (key) void send("set_gemini_key", { key, remember });
                            }}
                          >
                            <input
                              ref={geminiField}
                              type="password"
                              name="gemini"
                              aria-label="Gemini API key"
                              placeholder="Gemini API key"
                              autoComplete="off"
                              maxLength={512}
                              disabled={busy}
                              required
                            />
                            <button type="submit" id="save-gemini" disabled={busy}>
                              {setup?.gemini_saved ? "Replace saved key" : "Save securely"}
                            </button>
                            {!setup?.gemini_saved && (
                              <button type="submit" disabled={busy}>Use for session</button>
                            )}
                          </form>
                          {setup?.gemini_saved && (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => void send("forget_gemini_key")}
                            >
                              Forget saved key
                            </button>
                          )}
                        </section>
                        {setup?.calendar && (
                          <section
                            className="calendar-access"
                            aria-labelledby="calendar-heading"
                          >
                            <h4 id="calendar-heading">Google Calendar</h4>
                            {connecting && googleDeadline ? (
                              <GoogleCountdown deadline={googleDeadline} />
                            ) : (
                              <p role="status">
                                {connecting
                                  ? "Preparing Google sign-in. If prompted, select your Desktop OAuth client JSON."
                                  : setup.calendar.message}
                              </p>
                            )}
                            {googleError && <p role="alert">{googleError}</p>}
                            {connecting ? (
                              <button type="button" onClick={() => void send("cancel_google")}>
                                Cancel sign-in
                              </button>
                            ) : setup.calendar.action && (
                              <button
                                type="button"
                                disabled={busy || running}
                                onClick={() => void send("connect_google")}
                              >
                                {setup.calendar.action}
                              </button>
                            )}
                            {setup.calendar.writes && <>
                              <p>For one-confirmation imports, allow Calendar reads for this session.
                                This also applies to chat and can share selected entries with ChatGPT.
                                Writes still need approval.</p>
                              <button disabled={busy || running}
                                onClick={()=>void send("calendar_reads",{session:!sessionReads})}>
                                {sessionReads ? "Ask before Calendar reads" : "Allow Calendar reads this session"}
                              </button>
                            </>}
                          </section>
                        )}
                        <button onClick={() => void send("revoke")}>
                          Revoke access & cancel
                        </button>
                        <button
                          onClick={() => {
                            setConsole(true);
                            void send("checkpoint");
                          }}
                        >
                          Checkpoint status
                        </button>
                      </>
                    )}
                  </article>
                </>
              )}
            </div>
            {problem && (
              <div className="error" role="alert">
                {problem}
                <button onClick={() => setProblem("")}>
                  <X />
                </button>
              </div>
            )}
            {voicePanel}
            {consoleOpen && (
              <section className="console">
                <div className="line">
                  <Terminal />
                  Activity Console
                  <select
                    aria-label="Filter activity"
                    value={filter}
                    onChange={(e) => setFilter(e.target.value)}
                  >
                    {[
                      "all",
                      "model",
                      "plan",
                      "tool",
                      "worker",
                      "permission",
                      "skill",
                      "checkpoint",
                      "error",
                      "done",
                    ].map((f) => (
                      <option key={f}>{f}</option>
                    ))}
                  </select>
                  <button
                    aria-label="Close activity"
                    onClick={() => setConsole(false)}
                  >
                    <X />
                  </button>
                </div>
                <div>
                  {logs
                    .filter((row) => filter === "all" || filter === row.area)
                    .slice()
                    .reverse()
                    .map((l, i) => (
                      <div key={i}>
                        <b>[{l.area.toUpperCase()}]</b> {l.text}
                      </div>
                    ))}
                </div>
              </section>
            )}
            <div className="composer" hidden={page === "Timetable"}>
              {!!attachments.length && (
                <div className="attachment-draft">
                  <div className="attachment-strip">
                    {attachments.map((image, index) => (
                      <div key={index} className="attachment-preview">
                        <img src={image.url} alt={image.name} />
                        <button
                          type="button"
                          aria-label={`Remove image ${index + 1}`}
                          title={`Remove ${image.name}`}
                          onClick={() =>
                            setAttachments((current) =>
                              current.filter((_, i) => i !== index),
                            )
                          }
                        >
                          <X />
                        </button>
                      </div>
                    ))}
                  </div>
                  <small>
                    Images stay local until you send. Sending shares the
                    original files, including any metadata, with ChatGPT.
                  </small>
                </div>
              )}
              <form
                className="command"
                data-reduced={prefs.reduced}
                onPointerMove={({ currentTarget, clientX }) => {
                  if (prefs.liquidGlass) return;
                  const { left } = currentTarget.getBoundingClientRect();
                  currentTarget.style.setProperty("--reflection-x", `${clientX - left}px`);
                }}
                onPointerLeave={({ currentTarget }) => {
                  currentTarget.style.removeProperty("--reflection-x");
                }}
                onSubmit={submit}
                onPaste={(event) => {
                  const files = Array.from(event.clipboardData.files);
                  if (!files.length) return;
                  if (!event.clipboardData.getData("text/plain"))
                    event.preventDefault();
                  void addImages(files);
                }}
              >
                <span
                  className="command-rim"
                  aria-hidden="true"
                  onAnimationIteration={(event) => {
                    if (event.animationName !== "command-tint" || !(event.target instanceof HTMLElement)) return;
                    // Each highlight returns to its original color before picking the next hue.
                    const degrees = Math.round(Math.random() * 300 - 150);
                    event.target.style.setProperty("--rim-hue", `${degrees}deg`);
                  }}
                >
                  <span />
                  <span />
                  <span />
                  <span className="tinted" />
                  <span />
                  <span className="tinted" />
                </span>
                <input
                  ref={picker}
                  type="file"
                  multiple
                  accept="image/png,image/jpeg,image/webp"
                  aria-label="Select images"
                  hidden
                  onChange={(event) => {
                    const files = Array.from(event.currentTarget.files ?? []);
                    event.currentTarget.value = "";
                    void addImages(files);
                  }}
                />
                <button
                  type="button"
                  title="Attach images"
                  aria-label="Attach images"
                  disabled={!setup || busy || loadingImages}
                  onClick={() => picker.current?.click()}
                >
                  <Paperclip />
                </button>
                <input
                  aria-label="Command"
                  placeholder={prefs.liquidGlass ? "Message J.A.R.V.I.S." : "What should I do?"}
                  value={draft}
                  maxLength={16384}
                  onChange={(e) => setDraft(e.target.value)}
                />
                {!talking && (
                  <button
                    title="Start Gemini Live"
                    aria-label="Start voice"
                    type="button"
                    disabled={busy || !setup}
                    onClick={() => {
                      setProblem("");
                      if (setup?.gemini_configured === false) {
                        if (page === "Settings") geminiField.current?.focus();
                        else {
                          focusGemini.current = true;
                          go("Settings");
                        }
                        fail("Gemini Live needs an API key. Enter it in Settings under Gemini Live.");
                        return;
                      }
                      void send("voice");
                    }}
                  >
                    <Mic />
                  </button>
                )}
                {running || busy ? (
                  <button
                    type="button"
                    key="cancel"
                    className="primary"
                    aria-label="Cancel"
                    onClick={() => void send("cancel")}
                  >
                    <Square />
                  </button>
                ) : (
                  <button
                    key="send"
                    className="primary"
                    aria-label={
                      attachments.length ? "Send images to ChatGPT" : "Send"
                    }
                    title={
                      attachments.length ? "Send images to ChatGPT" : "Send"
                    }
                    disabled={
                      !setup ||
                      loadingImages ||
                      (!draft.trim() && !attachments.length)
                    }
                  >
                    <ArrowUp />
                  </button>
                )}
              </form>
            </div>
          </section>
        </>
      )}
      {approval && !closing && (
        <Confirm
          key={approval.id}
          request={approval}
          decide={(allow) => {
            void send("decide", { id: approval.id, allow });
            setApproval(undefined);
          }}
        />
      )}
      {closing && (
        <div className="overlay">
          <div>
            <h2>Quit J.A.R.V.I.S.?</h2>
            <p>Active work will be cancelled and pending access withdrawn.</p>
            <footer>
              <button onClick={() => setClosing(false)}>Stay</button>
              <button className="primary" onClick={() => void layout("quit")}>
                Quit
              </button>
            </footer>
          </div>
        </div>
      )}
    </main>
  );
}
