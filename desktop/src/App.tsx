import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Home,
  Layers,
  Folder,
  Settings,
  AudioLines,
  ArrowUp,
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
  PencilLine,
  ArrowUpRight,
  Box,
  Triangle,
  ChevronDown,
  MousePointer2,
  Play,
} from "lucide-react";
import "./Settings.css";
import { CircleAsk } from "./Ink";
import lessons from "./lessons.json";
import jet from "./jet-engine.json";
import piston from "./piston.json";
import lunar from "./lunar.json";
import molecule from "./molecule.json";
import mathExamples from "./math-examples.json";
import { Orb } from "./Orb";
import { GlassOrb } from "./GlassOrb";
import { OrbControl, OrbDemo } from "./OrbControl";
import { OrbPulse } from "./OrbPulse";
import { Skills, type SkillData } from "./Skills";
import { Timetable, TimetableTarget, type TimetableData } from "./Timetable";
import { Notebook, TaskActions, TaskControls, TaskDetail, type Book, type CheckpointMode } from "./Continuity";
import { Toolbox, type ToolData } from "./Toolbox";
import { CommandRim, mirrorShortcutKeys, quickControl, ShortcutSettings, useShortcut } from "./QuickAsk";
import { Sidebar, SidebarBody, SidebarLink } from "@/components/ui/sidebar";
import { Chat, AttachmentStrip, useImageDrag } from "./Chat";
import { InteractionDemo, ConnectionState, DecisionActions } from "./Interactions";
import "./interactions.css";
import type { Diagram } from "./Diagram";
import waterCycle from "./water-cycle.json";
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
type CalendarStatus = { message: string; action: string | null; reads?: boolean; writes?: boolean; gmail_writes?: boolean; can_enable_gmail?: boolean };
type Setup = {
  kind: "ready";
  model: string;
  effort: string;
  details: boolean;
  folders: boolean;
  inspection?:boolean;
  control?:boolean;
  vision?:boolean;
  web?:boolean;
  productivity?:boolean;
  calendar?: CalendarStatus;
  gemini_configured?: boolean;
  gemini_saved?: boolean;
};
type Task = {
  kind: "task";
  objective?: string | null;
  id: string;
  state: string;
  steps: { tool: string; label: string; historical: boolean; state: string; partial?:boolean; observed?:number|null }[];
  result?: string;
  error?: string;
};
type ChromeState = {
  kind: "chrome";
  status: "disconnected" | "pairing" | "reconnecting" | "connected" | "disconnecting";
  code?: string | null;
  error?: string | null;
};

function ChromeSettings({ chrome, disabled, send }: {
  chrome: ChromeState;
  disabled: boolean;
  send: (kind: string, fields?: Record<string, unknown>) => void;
}) {
  const [remember, setRemember] = useState(false);
  const [copy, setCopy] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const { status, code, error } = chrome;
  const off = status === "disconnected";
  async function copyCode() {
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code);
      setCopy("Copied");
    } catch {
      field.current?.select();
      setCopy("Press Ctrl+C");
    }
  }
  return (
    <section className="settings-block chrome-access" aria-labelledby="chrome-heading">
      <h3 id="chrome-heading">Google Chrome</h3>
      <p role="status">
        <ConnectionState state={status==="connected"?"connected":error?"failed":off?"idle":"connecting"}/>
        {off && "Pair the J.A.R.V.I.S. extension for chat and Quick Ask. Connecting registers the bridge for this Windows account."}
        {status === "pairing" && "Open J.A.R.V.I.S. paired Chrome in your browser. Paste this private code and select Pair within two minutes. Never send it in chat."}
        {status === "reconnecting" && "Reconnecting to the previously paired Chrome profile…"}
        {status === "connected" && "Connected · Ask about tabs in chat or Quick Ask. Review permissions here."}
        {status === "disconnecting" && "Disconnecting and cancelling active work…"}
      </p>
      {status === "pairing" && code && (
        <div className="line">
          <input ref={field} readOnly aria-label="Private pairing code" autoComplete="off"
            value={code} onClick={e => e.currentTarget.select()} spellCheck={false}/>
          <button type="button" onClick={copyCode}>{copy || "Copy code"}</button>
        </div>
      )}
      <p>
        Approved tab titles, origins and page content may reach ChatGPT.
        Gmail and Calendar work in separate requests in chat and Quick Ask. Voice and folder tools pause while paired.
      </p>
      {error && <p role="alert">{error}</p>}
      {off && <label className="chrome-remember">
        <input type="checkbox" checked={remember} onChange={event => setRemember(event.target.checked)} />
        Reconnect when I reopen J.A.R.V.I.S. while Chrome stays open
      </label>}
      <button type="button" disabled={off ? disabled : status === "disconnecting"}
        onClick={() => off ? send("connect_chrome", { remember }) : send("disconnect_chrome")}>
        {off ? "Connect Chrome" : status === "connected" ? "Disconnect Chrome" : "Cancel pairing"}
      </button>
    </section>
  );
}

type Approval = {
  id: string;
  seconds: number;
} & (
  | { kind: "permission"; path: string }
  | { kind: "chrome_approval"; preview: string; session: boolean }
  | { kind:"web_approval";preview:string }
  | { kind: "google_approval"; preview: string; write: boolean }
);
type Log = { kind: "activity"; area: string; text: string };
type ExaStatus = {
  source: "missing" | "environment" | "session" | "saved" | "unavailable";
  saved: boolean;
  unreadable: boolean;
  provider: "exa" | "brave";
};
export type Update =
  | { kind: "exa"; status: ExaStatus; message: string | null }
  | { kind: "exa_check"; message: string }
  | ChromeState
  | Setup
  | Task
  | Approval
  | Log
  | { kind: "voice"; state: string }
  | { kind: "voice_level"; source: "speaking" | "listening"; level: number }
  | { kind: "voice_error"; message: string }
  | { kind: "gemini_configured"; configured: boolean; saved: boolean }
  | { kind: "quick_sent"; text: string }
  | { kind: "quick_rejected" }
  | { kind: "busy"; active: boolean }
  | { kind: "calendar"; calendar: CalendarStatus; connecting: boolean; error: string | null }
  | { kind: "google_waiting"; seconds: number }
  | { kind: "delta"; text: string }
  | { kind: "answer"; text: string; usage: string }
  | { kind: "diagram"; diagram: Diagram }
  | { kind: "error"; message: string }
  | { kind: "skills"; data: SkillData }
  | { kind: "timetable"; data: TimetableData }
  | { kind: "calendar_reads"; session: boolean }
  | { kind: "profile_changed" }
  | { kind:"notebook";data:Book|null }
  | { kind:"public_web";enabled:boolean }
  | { kind: "toolbox"; data: Partial<ToolData> }
  | { kind: "decision"; id:string; accepted:boolean; allow:boolean }
  | { kind: "dismiss" };
const pages = [
  ["Home", Home],
  ["Tasks", Layers],
  ["Files", Folder],
  ["Skills", BookOpen],
  ["Tools", Wrench],
  ["Settings", Settings],
] as const;
const library = [jet,piston,lunar,molecule,...mathExamples,...lessons] as Diagram[];
const exampleGroups = [
  {name:"3D models", icon:Box, items:library.filter(item=>item.layout==="model")},
  {name:"Math & geometry", icon:Triangle, items:library.filter(item=>item.layout==="math")},
  {name:"Interactive lessons", icon:MousePointer2, items:library.filter(item=>["guide","quiz","mindmap"].includes(item.layout))},
];

const themes = ["Violet / Lime", "Blue / Tangerine", "Purple / Solar"];
const active = (t: Task) =>
  ["queued", "running", "awaiting_approval", "cancelling"].includes(t.state);
const displayKey = "display.liquid-glass";
const initial = {
  liquidGlass: true,
  particles: false,
  holdToTalk: true,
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
      holdToTalk: p.holdToTalk !== false,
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
  const chrome = request.kind === "chrome_approval";
  const web=request.kind==="web_approval";
  const title = web ? "Allow this public web request?" : chrome
    ? request.session ? "Allow Chrome access for this session?" : "Confirm exact Chrome action"
    : google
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
      className={chrome || google || web ? "approval google-approval" : "approval"}
      aria-labelledby="approval-title"
      onCancel={(e) => {
        e.preventDefault();
        act(false);
      }}
    >
      <h2 id="approval-title">{title}</h2>
      {chrome || google || web ? (
        <code
          dir="ltr"
          tabIndex={0}
          aria-label={web ? "Public web request preview" : chrome ? "Chrome request preview" : "Exact Google Workspace preview"}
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
      <DecisionActions decide={act} approve={chrome && request.session ? "Approve for session" : "Approve once"}/>
    </dialog>
  );
}
export function App() {
  const [prefs, setPrefs] = useState(preferences);
  const [themePreview, setThemePreview] = useState<number>();
  const [saveNote,setSaveNote] = useState("");
  const initialPrefs = useRef(prefs);
  const [tour,setTour] = useState(false);
  const shortcut = useShortcut();
  const inkShortcut=useShortcut(true);
  const [chrome, setChrome] = useState<ChromeState>({ kind: "chrome", status: "disconnected" });
  const chromeMode = chrome.status !== "disconnected";
  const pairing = chromeMode && chrome.status !== "connected";
  const [page, setPage] = useState<Page>("Home");
  const theme = page === "Settings" ? themePreview ?? prefs.theme : prefs.theme;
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
  const [query,setQuery]=useState("");
  const [mode,setMode]=useState<CheckpointMode>("off");
  const [web,setWeb]=useState(false);
  const [exa, setExa] = useState<ExaStatus>();
  const [exaMessage, setExaMessage] = useState<string | null>(null);
  const focusWeb = useRef(false);
  const publicWeb = useRef<HTMLElement>(null);
  const [book,setBook]=useState<Book>();
  const [saving,setSaving]=useState<Task>();
  const [procedure,setProcedure]=useState<string>();
  const term=query.trim().toLowerCase();
  const matches=term ? tasks.filter(t=>[t.objective,t.state,t.error,t.result,...t.steps.flatMap(s=>[s.label,s.tool,s.state])].some(v=>v?.toLowerCase().includes(term))) : tasks;
  const [draft, setDraft] = useState("");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [timetable, setTimetable] = useState<Attachment>();
  const [sessionReads,setSessionReads] = useState(false);
  const [timetableData, setTimetableData] = useState<TimetableData>();
  const [circling, setCircling] = useState<Attachment>();
  const [loadingImages, setLoadingImages] = useState(false);
  const readingImages = useRef(false);
  const profileEpoch = useRef(0);
  const messageId = useRef(0);
  const composing = useRef(false);
  composing.current = !!draft.trim() || attachments.length > 0 || loadingImages;
  const picker = useRef<HTMLInputElement>(null);
  const [folder, setFolder] = useState("");
  const nextDiagram = useRef<Diagram | undefined>(undefined);
  function showDiagram(diagram: Diagram) {
    void invoke("show_diagram", { diagram }).catch(() => fail("Could not open the visual explanation."));
  }
  const [messages, setMessages] = useState<
    { id: number; from: string; text: string; usage?: string; images?: Attachment[]; diagram?: Diagram }[]
  >([]);
  const [stream, setStream] = useState("");
  const [approval, setApproval] = useState<Approval>();
  const [problem, setProblem] = useState("");
  const [voice, setVoice] = useState("off");
  const audioLevel = useRef(0);
  const audioSource = useRef("off");
  const command = useRef<HTMLInputElement>(null);
  const anchor = useRef<HTMLDivElement>(null);
  const waitingAtHome = useRef(false);
  const previousBox = useRef<DOMRect | undefined>(undefined);
  const [demo, setDemo] = useState(false);
  const [pressed, setPressed] = useState(false);
  const [pulse, setPulse] = useState(0);
  const [mini, setMini] = useState(false);
  const [minimized, setMinimized] = useState(false);
  const [quietWindow, setQuietWindow] = useState(() =>
    document.hidden || window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => {
    const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setQuietWindow(document.hidden || motion.matches);
    motion.addEventListener("change", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      motion.removeEventListener("change", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, []);
  const reduceMotion = prefs.reduced || minimized || quietWindow;
  const miniRef = useRef(false);
  const [closing, setClosing] = useState(false);
  useEffect(() => {
    if (closing && approval) {
      void send("decide", { id: approval.id, allow: false });
      setApproval(undefined);
    }
  }, [closing, approval]);
  const blocked = closing || !!approval;
  useEffect(() => {
    void quickControl("block", {blocked}).catch(()=>{ if (blocked) void layout("restore"); });
  }, [blocked]);
  const [copied, setCopied] = useState("");
  const streamId = useRef<number | undefined>(undefined);
  const seen = useRef(0);
  const ime = useRef(false);
  const focusedByOrb = useRef(false);
  const [focusLap, setFocusLap] = useState(0);
  const [retry, setRetry] = useState("");
  const decision = useRef<{id:string; area:string} | undefined>(undefined);
  const [receipt, setReceipt] = useState("");
  const running = tasks.some(active);
  const talking = voice !== "off";
  const home = page === "Home";
  const voicePaused = chromeMode || !setup || busy;
  const dragging = useImageDrag(
    !tour && !demo && !circling && !minimized && !busy && !blocked && !mini &&
      !loadingImages && !pairing && page !== "Timetable", 3 - attachments.length,
  );
  const interactive = home && !mini && !blocked && !circling && !pairing && !minimized;
  const terminal = tasks[0]?.state;
  const holdEnabled = prefs.holdToTalk && ["off", "connecting", "ready"].includes(voice);
  const phase = approval || terminal === "awaiting_approval" ? "approval"
    : problem || voice === "disconnected" ? "error"
    : voice === "processing" ? "thinking"
    : voice === "interrupted" ? "cancelled"
    : talking ? voice
    : stream ? "streaming"
    : running || busy ? "thinking"
    : page === "Tasks" && terminal === "failed" ? "error"
    : page === "Tasks" && terminal === "cancelled" ? "cancelled" : "idle";

  function revealReply() {
    if (!waitingAtHome.current) return;
    waitingAtHome.current = false;
    previousBox.current = anchor.current?.getBoundingClientRect();
    setPage("Tasks");
  }
  useLayoutEffect(() => {
    const from = previousBox.current;
    previousBox.current = undefined;
    const node = anchor.current;
    if (!from?.width || !node || page !== "Tasks" || reduceMotion ||
        window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const to = node.getBoundingClientRect();
    if (!to.width) return;
    const dx = from.left - to.left + (from.width - to.width) / 2;
    const dy = from.top - to.top + (from.height - to.height) / 2;
    const slide = node.animate([
      { transform: `translate(${dx}px,${dy}px) scale(${from.width/to.width})`, opacity: 0.12 },
      { opacity: 0.18, offset: 0.84 },
      { transform: "none", opacity: 1 }
    ], { duration: 420, easing: "cubic-bezier(.2,.75,.2,1)" });
    return () => slide.cancel();
  }, [page, reduceMotion]);
  useEffect(() => {
    if (!interactive || reduceMotion) setPulse(0);
    if (reduceMotion) setFocusLap(0);
  }, [interactive, reduceMotion]);
  useEffect(() => {
    if (page !== "Settings") setThemePreview(undefined);
    if (page !== "Settings" || blocked || busy || running || mini) {
      setDemo(false);
      setTour(false);
    }
  }, [page, blocked, busy, running, mini]);
  const orb = prefs.particles ? (
    <Orb
      key={prefs.theme}
      phase={phase}
      reduced={reduceMotion}
      density={prefs.density}
    />
  ) : (
    <GlassOrb phase={phase} reduced={reduceMotion} quiet={prefs.liquidGlass}
      cinematic={!mini && (home || page === "Tasks")} suspended={minimized || demo || tour}
      pressed={pressed} pulse={pulse} level={audioLevel} />
  );
  function connectVoice() {
    if (voicePaused) {
      fail(chromeMode ? "Voice is paused while Chrome is paired. Disconnect Chrome in Settings to speak."
        : !setup ? "Still connecting to the desktop assistant." : "Finish the current task before starting voice.");
      return;
    }
    setProblem("");
    if (setup.gemini_configured === false) {
      if (page === "Settings") geminiField.current?.focus();
      else {
        focusGemini.current = true;
        go("Settings");
      }
      fail("Gemini Live needs an API key. Enter it in Settings under Gemini Live.");
      return;
    }
    setRetry("");
    void send("voice");
  }
  function log(area: string, text: string) {
    setLogs((rows) => [...rows.slice(-119), { kind: "activity", area, text }]);
  }
  function fail(message: string) {
    setProblem(message);
    log("error", message);
  }
  function send(kind: string, fields: Record<string, unknown> = {}) {
    return invoke("dispatch", { input: { kind, ...fields } }).catch(() => {
      if (kind === "ask") revealReply();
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
    try {
      localStorage.setItem(displayKey, JSON.stringify(prefs));
      if (prefs === initialPrefs.current) return;
      setSaveNote("Saved");
    } catch {
      setSaveNote("Changes not saved on this device");
      return;
    }
    const timer = window.setTimeout(() => setSaveNote(""), 1800);
    return () => clearTimeout(timer);
  }, [prefs]);
  useEffect(() => {
    if (!receipt) return;
    const timer = window.setTimeout(() => setReceipt(""), 4200);
    return () => clearTimeout(timer);
  }, [receipt]);
  useEffect(() => {
    if (page === "Tools" && focusWeb.current) {
      publicWeb.current?.focus();
      focusWeb.current = false;
    }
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
          case "exa":
            setExa(e.status);
            setExaMessage(e.message);
            break;
          case "exa_check":
            setExaMessage(e.message);
            break;
          case "public_web":
            setWeb(e.enabled);
            if(e.enabled){setBook(undefined);setSaving(undefined);}
            break;
          case "notebook":
            setBook(e.data??undefined);
            if(!e.data) setSaving(undefined);
            break;
          case "profile_changed":
            waitingAtHome.current = false;
            profileEpoch.current++;
            seen.current = 0;
            streamId.current = undefined;
            decision.current = undefined;
            setReceipt("");
            setRetry("");
            nextDiagram.current = undefined;
            setTasks([]);
            setQuery("");
            setMode("off");
            setLogs([]);
            setSaving(undefined);
            setBook(undefined);
            setProcedure(undefined);
            setToolbox(previous=>previous && {...previous,memory_text:undefined});
            setCircling(undefined);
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
          case "chrome":
            if(e.status!=="disconnected"){setMode("off");setBook(undefined);setSaving(undefined);}
            setChrome(e);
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
          case "voice_level":
            if (e.source === audioSource.current) audioLevel.current = e.level;
            break;
          case "voice":
            audioSource.current = e.state;
            audioLevel.current = 0;
            setVoice(e.state);
            break;
          case "voice_error":
            setRetry(e.message);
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
            streamId.current = undefined;
            revealReply();
            fail(e.message);
            setStream("");
            break;
          case "quick_sent": {
            setProblem("");
            const id = ++messageId.current;
            setMessages(rows => [...rows.slice(-23), { id, from: "You", text: e.text }]);
            setPage("Tasks");
            break;
          }
          case "busy":
            if (!e.active) revealReply();
            setBusy(e.active);
            break;
          case "task":
            if (active(e)) revealReply();
            setTasks((rows) =>
              [e, ...rows.filter((t) => t.id !== e.id)].slice(0, 16),
            );
            break;
          case "delta":
            if (!e.text) return;
            streamId.current ??= ++messageId.current;
            if (e.text.trim()) revealReply();
            setStream((text) => (text + e.text).slice(-65536));
            break;
          case "diagram":
            nextDiagram.current = e.diagram;
            showDiagram(e.diagram);
            break;
          case "answer": {
            revealReply();
            const id = streamId.current ?? ++messageId.current;
            streamId.current = undefined;
            const diagram = nextDiagram.current;
            nextDiagram.current = undefined;
            setMessages((rows) => [
              ...rows.slice(-23),
              { id, from: "J.A.R.V.I.S.", text: e.text, usage: e.usage, diagram },
            ]);
            setStream("");
            break;
          }
          case "decision":
            if (decision.current?.id === e.id) {
              const {area} = decision.current;
              decision.current = undefined;
              setReceipt(!e.accepted ? "Decision expired or withdrawn"
                : area + (e.allow ? " approved · execution separate" : " denied"));
            }
            break;
          case "permission":
          case "chrome_approval":
          case "web_approval":
          case "google_approval":
            if (miniRef.current) void layout("expand");
            setReceipt("");
            setApproval(e);
            break;
          case "dismiss":
            setApproval(undefined);
            break;
        }
      }, { target: "main" }),
      listen<string>("lesson-draft",({payload})=>{
        if (!live) return;
        if(miniRef.current)void layout("expand");
        go("Tasks");
        if(composing.current || readingImages.current){
          setProblem("Your draft is still here. Finish or clear it before choosing the lesson follow-up again.");
          return;
        }
        composing.current=true;
        setDraft(payload);
      }),
      listen("quick-open", () => {
        if (!live) return;
        if (miniRef.current) void layout("expand");
        go("Tasks");
      }),
      // WebView2 can keep document.hidden false while the native window is iconic.
      listen<{ width: number; height: number }>("tauri://resize", ({ payload }) => {
        if (live) setMinimized(payload.width === 0 || payload.height === 0);
      }, { target: { kind: "Window", label: "main" } }),
      listen<string>("quick-error", ({payload})=>{ if (live) setProblem(payload); }),
      listen("closing", () => {
        if (!live) return;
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
      }, { target: "main" });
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

  function requestTimetable(request: Record<string, unknown>) {
    setBusy(true);
    void send("timetable", { request });
  }
  async function dropTimetable(files: File[]) {
    if (!setup || pairing || busy || running || closing || approval || readingImages.current) return;
    const epoch = profileEpoch.current;
    readingImages.current = true;
    setLoadingImages(true);
    try {
      if (files.length !== 1) throw new Error("Choose one timetable image.");
      checkAttachmentBatch(files);
      const [image] = await readAttachments(files);
      if (epoch !== profileEpoch.current) return;
      setProblem("");
      setTimetableData(undefined);
      setTimetable(image);
      setPage("Timetable");
      requestTimetable({action:"analyze", image:image.url.split(",")[1]});
    } catch (error) {
      if (epoch !== profileEpoch.current) return;
      fail(error instanceof Error ? error.message : "Could not read that timetable.");
    } finally {
      readingImages.current = false;
      setLoadingImages(false);
    }
  }
  async function addImages(files: File[]) {
    if (!files.length || busy || readingImages.current) return;
    const epoch = profileEpoch.current;
    readingImages.current = true;
    setLoadingImages(true);
    try {
      checkAttachmentBatch([...attachments, ...files]);
      const images = await readAttachments(files);
      if (epoch !== profileEpoch.current) return;
      setAttachments((current) => [...current, ...images]);
      setProblem("");
    } catch (error) {
      if (epoch !== profileEpoch.current) return;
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
      pairing ||
      ime.current || blocked || circling || (!draft.trim() && !attachments.length) ||
      busy ||
      running ||
      !setup ||
      readingImages.current
    )
      return;
    if (new TextEncoder().encode(draft).length > 16384) {
      setProblem("Shorten your message to 16 KiB or less. Your draft is still here.");
      return;
    }
    const id = ++messageId.current;
    setProblem("");
    waitingAtHome.current = home && !prefs.particles && !attachments.length;
    if (!waitingAtHome.current) setPage("Tasks");
    setQuery("");
    setBusy(true);
    if (!reduceMotion) setFocusLap(-id);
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
          id,
          from: "You",
          text: draft,
          images: attachments.length ? attachments.filter(image => !image.transient) : undefined,
        },
      ];
    });
    if (page==="Tasks" && mode!=="off" && !chromeMode && !attachments.length) {
      void send("workflow",{text:draft,pause:mode==="pause"});
    } else void send(
      "ask",
      attachments.length
        ? {
            text: draft,
            images: attachments.map(({ url }) => url.split(",")[1]),
          }
        : { text: draft },
    );
    setMode("off");
    setDraft("");
    setAttachments([]);
  }
  function go(next: Page) {
    waitingAtHome.current = false;
    if(next!=="Tasks"){setMode("off");setQuery("");}
    if(next!=="Tools")setSaving(undefined);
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
    <div className="voice" data-phase={voice}>
      <AudioLines />
      <span role="status">{voice === "disconnected" ? "Disconnected · microphone off"
        : voice === "listening" ? "Recording · listening" : voice}</span>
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
  const status = approval || terminal === "awaiting_approval" ? "Review the approval request"
    : problem ? "Needs attention"
    : !setup ? "Connecting locally"
    : stream ? "Answering"
    : talking
      ? "Gemini Live · " + voice
      : running
        ? "Worker active"
        : busy
          ? "Thinking"
          : chrome.status === "connected" ? "Chrome connected" : pairing ? "Pairing Chrome in Settings" : "Ready for a task";
  const background =
    !mini && page !== "Effects" && !approval && !closing
      ? prefs.appBackground
      : "off";
  return (
    <main
      data-theme={theme}
      data-reduced={reduceMotion}
      data-liquid={prefs.liquidGlass}
      className={mini ? "compact" : ""}
      data-previewing={themePreview !== undefined && page==="Settings"}
      onDragOver={(event) => {
        if (event.dataTransfer.types.includes("Files")) event.preventDefault();
      }}
      onDrop={(event) => {
        event.preventDefault();
        if (!mini && !blocked && !demo && !tour && !circling && !pairing && page !== "Timetable" &&
            !(event.target instanceof Element && event.target.closest("dialog")))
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
                key={background + String(prefs.liquidGlass)}
                effect={background}
                background
                reduced={reduceMotion}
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
                {receipt ? <span role="status" className="decision-note">{receipt}</span> :
                  setup ? "Local session" : "Connecting"}
              </small>
              <div className="spacer" />
              {tools}
              <button aria-label="Draw over desktop" title="Draw over desktop" disabled={!!approval || busy || running}
                onClick={() => void invoke("open_ink").catch(() => fail("Could not open desktop ink."))}>
                <PencilLine/>
              </button>
              <button
                title="Floating orb"
                aria-label="Floating orb"
                disabled={!!approval}
                onClick={() => void layout("orb")}
              >
                <Minimize2 />
              </button>
            </header>
            <div className={"workspace " + (home ? "home" : "")}>
              {page !== "Timetable" && (
                <aside className={home ? "welcome" : undefined}>
                  <div ref={anchor} className="orb-anchor">
                    {orb}
                    {home && !prefs.particles && <OrbControl
                      disabled={!interactive} voice={voice} problem={problem}
                      canHold={holdEnabled}
                      press={setPressed} connect={connectVoice}
                      focus={() => {
                        focusedByOrb.current = true;
                        command.current?.focus({preventScroll:true});
                        focusedByOrb.current = false;
                        if (!reduceMotion) setPulse(n => n + 1);
                      }}
                      dispatch={(kind,id) => {
                        void invoke("dispatch", {input:{kind,id}}).catch(() =>
                          fail("Voice control unavailable. Check Gemini Live and wait for Ready."));
                      }}
                    />}
                  </div>
                  {home ? <div aria-live="polite">
                      <h1>
                        {!prefs.liquidGlass
                          ? "Local assistant workspace"
                          : setup && phase === "idle"
                            ? "What would you like to do?"
                            : status}
                      </h1>
                      {!prefs.liquidGlass && <p>{status}</p>}
                      <small>
                        {talking
                          ? (voice === "listening" && pressed ? "Release to finish · Esc to cancel" : "Gemini Live voice")
                          : setup && <>
                              <span className="orb-model">{setup.model} · {setup.effort}</span>
                              {holdEnabled && !prefs.particles && !busy && !problem &&
                                <span className="orb-hint">{chromeMode ? "Click to type · Voice paused while paired" :
                                  setup.gemini_configured === false ? "Click to type · Set up Gemini Live in Settings" :
                                  "Click to type · Hold to talk to Gemini Live"}</span>}
                            </>}
                      </small>
                    </div> : <small>{status}</small>}
                </aside>
              )}
              {home ? (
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
                      disabled={!setup || pairing || busy || running || closing || loadingImages || talking}/>
                  </div>
              ) : (
                  <article className={page === "Settings" ? "desktop-settings" : undefined}>
                    {(timetable || timetableData) && <Timetable image={timetable} data={timetableData}
                      visible={page === "Timetable"} busy={busy || running || loadingImages}
                      chromeMode={chromeMode}
                      canRead={!pairing && !!setup?.calendar?.reads} canWrite={!pairing && !!setup?.calendar?.writes}
                      request={requestTimetable} cancel={()=>void send("cancel")}
                      close={()=>go("Home")} settings={()=>go("Settings")}/>}
                    {page === "Tasks" && (
                      <>
                        <h2>Workspace</h2>
                        <TaskControls filter={query} search={setQuery} mode={mode} change={setMode}
                          disabled={chromeMode||busy||running||!!attachments.length}/>
                        {book?.recall && <small className="recall-status">Profile {book.profile} · Notebook recall on for text</small>}
                        {term && !matches.length && <p>No matching tasks in this session. Check your saved summaries in Tools.</p>}
                        {logs.some(l=>l.area==="desktop") && !term && <details className="guide-records">
                          <summary>Recent desktop checks</summary>
                          {logs.filter(l=>l.area==="desktop").slice(-10).reverse().map((l,i)=><p key={i}>{l.text}</p>)}
                        </details>}
                        {!tasks.length && !messages.length && !stream && (
                          <p>Start a task or ask a question below.</p>
                        )}
                        {matches.map((t) => (
                          <section className="task" key={t.id}>
                            <TaskDetail task={t} reduced={reduceMotion}/>
                            <TaskActions task={t} busy={busy||running} paired={chromeMode||web}
                              learn={text=>{setProcedure(text);go("Skills");}}
                              save={()=>{setSaving(t);go("Tools");if(!book?.session)void send("notebook",{request:{action:"open"}});}}
                              recover={()=>go("Tools")}/>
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
                        <Chat messages={messages} stream={stream} streamId={streamId.current}
                          seen={seen} reduced={reduceMotion} disabled={busy || loadingImages}
                          reuseImage={reuseImage} showDiagram={showDiagram}/>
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
                              chromeMode ||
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
                      <Skills data={skills} busy={busy || running} draft={procedure} onDraftConsumed={()=>setProcedure(undefined)}
                        request={request => void send("skills", { request })} />
                    )}
                    {page === "Tools" && (
                      <div className="tools-view">
                        <Toolbox data={toolbox} busy={busy || running || pairing} paired={chromeMode} productivity={setup?.productivity}
                          request={request => void send("toolbox", { request })}>
                          <Notebook web={web} key={book?.session ?? 0} data={book} paired={chromeMode} busy={busy||running}
                            request={request=>void send("notebook",{request})} summary={saving} cancel={()=>setSaving(undefined)}/>
                          {setup?.web && <section className="public-web" ref={publicWeb} tabIndex={-1}>
                            <h3>Public web</h3>
                            <p>{chromeMode?"Disconnect Chrome first. ":""}Review each search and public page request. While on, this closes your notebook and pauses Chrome pairing and desktop guides.</p>
                            <button disabled={busy||running||chromeMode} onClick={()=>void send("public_web",{enabled:!web})}>{web?"Turn off public web":"Enable public web"}</button>
                          </section>}
                          <details className="capabilities">
                            <summary>Capability readiness</summary>
                            <dl>{[
                              ["Native ChatGPT",toolbox?.profiles?.some(p=>p.active)?"Profile selected · "+(setup?.model||"default"):"Connect a profile below"],
                              ["Quick Ask",shortcut.error||shortcut.binding||"Enable in Settings"],
                              ["Productivity",!setup?.productivity?"Needs productivity access at launch":chromeMode?"Local schedules available · goal reads paused":"Approved goal reads and local schedules in Tools"],
                              ["Public web",web?"Ask every time":setup?.web?"Enable in Tools":"Needs web access at launch"],
                              ["Chrome",web?"Turn off public web first":chrome.status==="disconnected"?"Connect in Settings":chrome.status],
                              ["Folder inventory",chromeMode?"Disconnect Chrome first":setup?.folders?"Approval required per folder":"Needs system details and folder access at launch"],
                              ["Screen guides",web?"Turn off public web first":setup?.inspection?"Inspection approval required":"Needs UI inspection at launch"],
                              ["Screen capture",setup?.vision?"Review each crop before sending":"Needs window vision at launch"],
                              ["Desktop control",setup?.control?"Exact confirmation per action":"Needs UI control at launch"],
                              ["Calendar",pairing?"Finish Chrome pairing first":setup?.calendar?.message||"Check Settings"],
                              ["Voice",chromeMode?"Disconnect Chrome first":setup?.gemini_configured?"Key configured · audio untested":"Configure Gemini in Settings"],
                            ].map(([name,value])=><div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
                            <button onClick={()=>go("Settings")}>Open settings</button>
                          </details>
                        </Toolbox>
                      </div>
                    )}
                    {page === "Effects" && (
                      <EffectsPage
                        back={() => go("Settings")}
                        reduced={reduceMotion}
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
                        <section className="settings-block" id="shortcuts" ref={mirrorShortcutKeys}>
                          <h3>Shortcuts</h3>
                          <p>Works in any app. Press the shortcut again or Esc to close.</p>
                          <ShortcutSettings shortcut={shortcut}/>
                          <ShortcutSettings shortcut={inkShortcut}/>
                          <p className="shortcut-note">Circle &amp; explain works while Chrome stays connected. Review crops before sharing. Use Desktop ink over an app for Guide this app or Ask about control.</p>
                        </section>
                        <ChromeSettings key={chrome.status} chrome={chrome} disabled={busy || running || !setup} send={send}/>
                        <section className="settings-block" id="appearance">
                          <h3>Appearance {saveNote && <small role="status" className="save-note">{saveNote}</small>}</h3>
                          <div className="theme-options" role="group" aria-label="Color theme">
                            {themes.map((label, i) => (
                              <button
                                className="option"
                                aria-pressed={prefs.theme === i}
                                key={label}
                                data-theme={i}
                                onPointerEnter={e => { if (e.pointerType !== "touch") setThemePreview(i); }}
                                onPointerLeave={() => setThemePreview(undefined)}
                                onFocus={() => setThemePreview(i)}
                                onBlur={() => setThemePreview(undefined)}
                                onClick={() => {setThemePreview(undefined);setPrefs({ ...prefs, theme: i });}}
                              >
                                <i />
                                {label}
                                {prefs.theme === i && <Check />}
                              </button>
                            ))}
                          </div>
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
                          {!prefs.particles && <label>
                            Hold orb to talk with Gemini Live
                            <input type="checkbox" checked={prefs.holdToTalk}
                              onChange={e => setPrefs({...prefs, holdToTalk:e.target.checked})}/>
                          </label>}
                          <button type="button" disabled={busy || running || blocked} onClick={() => setDemo(true)}>Preview orb</button>{" "}
                          <button type="button" disabled={busy || running || blocked} onClick={()=>setTour(true)}>Preview interactions</button>{" "}
                          <button type="button" onClick={() => go("Effects")}>
                            Experimental Effects
                          </button>
                        </section>
                        <section className="settings-block" id="lessons">
                          <h3>Visual explanations</h3>
                          <div className="lesson-library">
                            <button type="button" className="sample-lesson" onClick={()=>showDiagram(waterCycle as Diagram)}>
                              <Play/>Preview visual explanation
                            </button>
                            {exampleGroups.map(({name,icon:Icon,items})=><details key={name}>
                              <summary><Icon/>{name}<small>{items.length}</small><ChevronDown/></summary>
                              <div>{items.map(example=>
                                <button key={example.title} type="button" onClick={()=>showDiagram(example)}>
                                  {example.title}{example.layout==="mindmap"?" · Mind map":example.layout==="guide"?" · Click tutorial":""}<ArrowUpRight/>
                                </button>
                              )}</div>
                            </details>)}
                          </div>
                        </section>
                        <section className="settings-block" id="providers">
                          <h3>Access &amp; providers</h3>
                        <div className="skill-actions">
                          <button onClick={() => go("Skills")}>Manage skills</button>
                          <button onClick={() => go("Tools")}>Accounts & tools</button>
                        </div>
                          {setup && <p>{setup.model} · {setup.effort}</p>}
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
                          <section className="gemini-access" aria-labelledby="exa-heading">
                            <h4 id="exa-heading">Web search · Exa</h4>
                            {!setup?.web ? <p>Launch with --allow-web to set up web search.</p> : exa && <>
                              <p role="status">
                                {{session: "Session only", saved: "Securely saved", environment: "Environment variable (EXA_API_KEY)",
                                  missing: "Missing key", unavailable: "Key unavailable"}[exa.source]}
                                {exa.unreadable && " · Saved key is unreadable. Replace or forget it, or use a session key."}
                                {exaMessage && <> · {exaMessage}</>}
                              </p>
                              <p>Exa receives approved search queries. Saving a key does not test it or enable Public web.</p>
                              {exa.provider === "brave" && <p>Brave is selected. Saving an Exa key won’t change your search provider.</p>}
                              <form autoComplete="off" onSubmit={event => {
                                event.preventDefault();
                                const field = event.currentTarget.elements.namedItem("exa") as HTMLInputElement;
                                const key = field.value.trim();
                                field.value = "";
                                const remember = (event.nativeEvent as SubmitEvent).submitter?.id === "save-exa";
                                void send("set_exa_key", {key, remember});
                              }}>
                                <input name="exa" type="password" aria-label="Exa API key" placeholder="Exa API key"
                                  required autoComplete="off" spellCheck={false} maxLength={512} disabled={busy || running || pairing} />
                                <button type="submit" id="save-exa" disabled={busy || running || pairing}>Save securely</button>
                                <button type="submit" disabled={busy || running || pairing}>Use for session</button>
                              </form>
                              <div className="skill-actions">
                                {(exa.saved || exa.unreadable || exa.source === "session") &&
                                  <button disabled={busy || running || pairing} onClick={() => void send("forget_exa_key")}>Forget saved key</button>}
                                <button onClick={() => { focusWeb.current = true; go("Tools"); }}>Open Public web</button>
                              </div>
                              {exa.source === "session" && <p>Forgetting clears both the session and saved Exa keys.</p>}
                              {chromeMode && <p>Disconnect Chrome before enabling Public web.</p>}
                            </>}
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
                                  <ConnectionState state={connecting?"connecting":googleError?"failed":setup.calendar.reads?"connected":"idle"}/>
                                  {connecting
                                    ? "Preparing Google sign-in. If prompted, select your Desktop OAuth client JSON."
                                    : pairing ? "Finish Chrome pairing first." : setup.calendar.message}
                                </p>
                              )}
                            {chrome.status === "connected" && <p>Ask about Calendar or Gmail in separate messages. Tab contents stay out of both. Event changes require approval.</p>}
                            {!pairing && setup.calendar.writes && <>
                              <p>For one-confirmation imports, allow Calendar reads for this session.
                                This also applies to chat and can share selected entries with ChatGPT.
                                Writes still need approval.</p>
                              <button disabled={busy || running}
                                onClick={()=>void send("calendar_reads",{session:!sessionReads})}>
                                {sessionReads ? "Ask before Calendar reads" : "Allow Calendar reads this session"}
                              </button>
                            </>}
                              {googleError && <p role="alert">{googleError}</p>}
                              {connecting ? (
                                <button type="button" onClick={() => void send("cancel_google")}>
                                  Cancel sign-in
                                </button>
                              ) : setup.calendar.action && (
                                <button
                                  type="button"
                                  disabled={pairing || busy || running}
                                  onClick={() => void send("connect_google")}
                                >
                                  {setup.calendar.action}
                                </button>
                              )}
                            </section>
                          )}
                          {setup?.calendar && (
                            <section className="calendar-access" aria-labelledby="gmail-heading">
                              <h4 id="gmail-heading">Gmail</h4>
                              <p>{!setup.calendar.reads
                                ? setup.calendar.action ? "Connect Google above to read mail and calendar events." : "Google access is unavailable. Check the Google Calendar status above."
                                : setup.calendar.gmail_writes
                                  ? "Gmail drafts and sending are enabled. Review each delivery here before sending."
                                  : setup.calendar.can_enable_gmail ? "You can search and read mail. Drafts and sending require Gmail compose access." : "This session allows mail reads only."}</p>
                              {setup.calendar.reads && <p>Approved messages may be shared with ChatGPT. Chrome can stay connected.</p>}
                              {setup.calendar.can_enable_gmail && !connecting && (
                                <button type="button" disabled={pairing || busy || running}
                                  onClick={() => void send("enable_gmail")}>
                                  Enable Gmail drafts and sending
                                </button>
                              )}
                            </section>
                          )}
                          <div className="session-actions">
                            <button onClick={() => void send("revoke")}>
                              Revoke access &amp; cancel
                            </button>
                            <button onClick={() => {
                              setConsole(true);
                              void send("checkpoint");
                            }}>Checkpoint status</button>
                          </div>
                        </section>
                      </>
                    )}
                  </article>
              )}
            </div>
            {(shortcut.error || inkShortcut.error) && page !== "Settings" && <div className="error" role="alert">
              {shortcut.error || inkShortcut.error} <button onClick={()=>go("Settings")}>Shortcut settings</button>
            </div>}
            {problem && (
              <div className="error" role="alert">
                {problem}
                {retry === problem && voice === "off" &&
                  <button disabled={voicePaused || blocked} onClick={connectVoice}>Retry voice</button>}
                <button aria-label="Dismiss error" onClick={() => setProblem("")}>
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
                  <AttachmentStrip images={attachments} reduced={reduceMotion}
                    remove={index=>setAttachments(current=>current.filter((_,i)=>i!==index))}/>
                  <small>
                    {attachments.length === 1 && <button type="button" disabled={busy || loadingImages}
                      onClick={()=>setCircling(attachments[0])}>Circle &amp; Ask</button>}{" "}
                    {attachments.length===1 && attachments[0].transient
                      ? "Only this crop will be shared with ChatGPT when you send."
                      : "Images stay local until you send. Sending shares the original files, including any metadata, with ChatGPT."}
                  </small>
                </div>
              )}
              <form
                className="command"
                data-drag={dragging}
                data-reduced={reduceMotion}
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
                <CommandRim/>
                {!!focusLap && !reduceMotion &&
                  <svg key={focusLap} onAnimationEnd={()=>setFocusLap(0)} aria-hidden="true" className={focusLap < 0 ? "focus-lap sent" : "focus-lap"}>
                    <rect pathLength="100" width="100%" height="100%" rx="16"/>
                  </svg>}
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
                  ref={command}
                  onFocus={() => {
                    if (!focusedByOrb.current && !reduceMotion && !blocked) setFocusLap(n => Math.abs(n)+1);
                  }}
                  onCompositionStart={()=>{ime.current=true;}}
                  onCompositionEnd={()=>{ime.current=false;}}
                  onBlur={()=>{ime.current=false;}}
                  disabled={pairing}
                  placeholder={prefs.liquidGlass ? "Message J.A.R.V.I.S." : "What should I do?"}
                  value={draft}
                  maxLength={16384}
                  onChange={(e) => setDraft(e.target.value)}
                />
                {!talking && (
                  <button
                    title={chromeMode ? "Disconnect Chrome to resume voice" : "Start Gemini Live"}
                    aria-label="Start voice"
                    type="button"
                    disabled={chromeMode || busy || !setup}
                    onClick={connectVoice}
                  >
                    <Mic />
                  </button>
                )}
                {running || busy ? (
                  <button
                    type="button"
                    key="cancel"
                    className="primary stop-command"
                    aria-label="Cancel"
                    onClick={() => void send("cancel")}
                  >
                    <Square />
                  </button>
                ) : (
                  <button
                    key="send"
                    className="primary send-command"
                    aria-label={
                      attachments.length ? "Send images to ChatGPT" : "Send"
                    }
                    title={
                      attachments.length ? "Send images to ChatGPT" : "Send"
                    }
                    disabled={
                      !setup || pairing || blocked ||
                      loadingImages ||
                      (!draft.trim() && !attachments.length)
                    }
                  >
                    <ArrowUp />
                  </button>
                )}
              </form>
            </div>
            {!!pulse && interactive && !reduceMotion && <OrbPulse key={pulse} sequence={pulse}/>}
          </section>
        </>
      )}
      {tour && page === "Settings" && !blocked && !mini && !busy && !running &&
        <InteractionDemo reduced={reduceMotion} close={() => setTour(false)}/>}
      {demo && page === "Settings" && !blocked && !mini && !busy && !running &&
        <OrbDemo reduced={reduceMotion} close={() => setDemo(false)}/>}
      {circling && !approval && !closing && <CircleAsk image={circling} onClose={crop=>{
        setCircling(undefined);
        if (!crop) return;
        setAttachments([crop]);
        if (!draft.trim()) setDraft("Explain what’s in this circled area.");
      }}/>}
      {approval && !closing && (
        <Confirm
          key={approval.id}
          request={approval}
          decide={(allow) => {
            decision.current = { id: approval.id, area: approval.kind === "permission" ? "Folder access"
              : approval.kind === "chrome_approval" ? "Chrome request" : approval.kind === "web_approval"
                ? "Public web request" : approval.write ? "Google change" : "Google access" };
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
