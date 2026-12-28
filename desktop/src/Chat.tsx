import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { motion } from "framer-motion";
import { Activity, ArrowDown, ChevronDown, X } from "lucide-react";
import type { Diagram } from "./Diagram";
import { ResponseMarkdown } from "./Markdown";
import { isImageType, type Attachment } from "./attachments";
import "./Chat.css";

type Message = { id: number; from: string; text: string; usage?: string; images?: Attachment[]; diagram?: Diagram };
type ChatProps = {
  messages: Message[];
  stream: string;
  streamId?: number;
  seen: RefObject<number>;
  reduced: boolean;
  disabled: boolean;
  reuseImage: (image: Attachment) => void;
  showDiagram: (diagram: Diagram) => void;
};

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function MessageRow({ message, draft, seen, reduced, disabled, reuseImage, showDiagram }:
  Omit<ChatProps, "messages" | "stream" | "streamId"> & {message: Message; draft: boolean}) {
  const node = useRef<HTMLElement>(null);
  const { id, from, text, images, diagram, usage } = message;
  const user = from === "You";
  useLayoutEffect(() => {
    if (id <= seen.current || reduced || reducedMotion() || document.hidden) return;
    const animation = node.current?.animate?.([
      {opacity: .3, transform: user ? "translateY(6px)" : "translateY(3px)"},
      {opacity: 1, transform: "none"},
    ], {duration: user ? 165 : 210, easing: "cubic-bezier(.2,.75,.2,1)"});
    return () => animation?.cancel();
  }, [id, seen, user, reduced]);

  return <section className="message" ref={node} data-author={user ? "user" : "assistant"}>
    <small>{from}{draft && <span role="status">Replying…</span>}</small>
    {user ? <p>{text}</p> : <ResponseMarkdown text={text} draft={draft} />}
    {!!images?.length && <div className="attachment-strip">
      {images.map((image, index) => (
        <button key={index} type="button" disabled={disabled}
          onClick={() => reuseImage(image)} title={`Attach ${image.name} again`}>
          <img src={image.url} alt={image.name} />
        </button>
      ))}
    </div>}
    {diagram && <button onClick={() => showDiagram(diagram)}>Reopen diagram</button>}
    {usage && <details><summary><Activity aria-hidden="true"/>Usage<ChevronDown aria-hidden="true"/></summary>{usage}</details>}
  </section>;
}

// Navigation unmounts Tasks. Remember only the viewport for this in-memory session.
const positions = new WeakMap<RefObject<number>, {top: number; unread: boolean; following: boolean}>();
const bottom = (box: HTMLElement) => Math.max(0, box.scrollHeight - box.clientHeight);

export function Chat({ messages, stream, streamId, seen, reduced, ...actions }: ChatProps) {
  const content = useRef<HTMLDivElement>(null);
  const rows = stream && streamId != null
    ? [...messages, {id: streamId, from: "J.A.R.V.I.S.", text: stream}]
    : messages;
  const latest = rows.at(-1);
  const [unread, setUnread] = useState(false);
  const following = useRef(true);
  const jumping = useRef(false);
  const mounted = useRef(false);
  const viewport = () => content.current?.closest<HTMLElement>(".preview-scroll, article");

  useLayoutEffect(() => {
    const box = viewport();
    const list = content.current;
    if (!box || !list) return;
    const previous = positions.get(seen);
    if (previous && seen.current && list.childElementCount) {
      following.current = previous.following;
      box.scrollTop = previous.top;
      setUnread(previous.unread);
    }
    const track = () => {
      if (jumping.current) return;
      following.current = bottom(box) - box.scrollTop <= 56;
      if (following.current) setUnread(false);
    };
    const follow = () => {
      if (following.current && !jumping.current && list.childElementCount) box.scrollTop = bottom(box);
    };
    const interrupt = () => {
      jumping.current = false;
      track();
    };
    const finish = () => {
      if (!jumping.current) return;
      jumping.current = false;
      follow();
    };
    const observer = window.ResizeObserver && new ResizeObserver(follow);
    observer?.observe(list);
    observer?.observe(box);
    box.addEventListener("scroll", track);
    box.addEventListener("scrollend", finish);
    box.addEventListener("wheel", interrupt, {passive: true});
    box.addEventListener("pointerdown", interrupt);
    box.addEventListener("keydown", interrupt);
    return () => {
      positions.set(seen, {top: box.scrollTop, following: following.current, unread: !!box.querySelector(".jump-latest")});
      observer?.disconnect();
      box.removeEventListener("scroll", track);
      box.removeEventListener("scrollend", finish);
      box.removeEventListener("wheel", interrupt);
      box.removeEventListener("pointerdown", interrupt);
      box.removeEventListener("keydown", interrupt);
    };
  }, [seen]);

  useLayoutEffect(() => {
    const box = viewport();
    if (!latest || !box) {
      following.current = true;
      jumping.current = false;
      mounted.current = false;
      setUnread(false);
      return;
    }
    if (latest.id < seen.current) {
      // A cancelled or failed draft disappeared, so there is no new reply.
      setUnread(false);
      return;
    }
    const fresh = latest.id > seen.current || mounted.current;
    mounted.current = true;
    seen.current = Math.max(seen.current, latest.id);
    if (jumping.current) return;
    if (following.current) box.scrollTop = bottom(box);
    else if (fresh) setUnread(true);
  }, [seen, latest?.id, latest?.text, stream]);

  function jump() {
    const box = viewport();
    if (!box) return;
    setUnread(false);
    box.focus({preventScroll: true});
    following.current = true;
    jumping.current = !reduced && !reducedMotion() && bottom(box) > box.scrollTop;
    box.scrollTo({top: bottom(box), behavior: jumping.current ? "smooth" : "auto"});
  }
  return <>
    <div className="chat-transcript" ref={content}>
      {rows.map(message => <MessageRow key={message.id} message={message}
        draft={message.id === streamId && !!stream} seen={seen} reduced={reduced} {...actions}/>)}
    </div>
    {unread && <div className="jump-anchor">
      <button type="button" className="jump-latest" onClick={jump}><ArrowDown />Jump to latest</button>
    </div>}
  </>;
}

// Filenames can repeat and reattaching a sent image can reuse the same object.
const keys = new WeakMap<Attachment, number>();
let nextKey = 0;
function previewKey(image: Attachment, index: number, images: Attachment[]) {
  if (!keys.has(image)) keys.set(image, ++nextKey);
  const occurrence = images.slice(0, index).filter(other => other === image).length;
  return `${keys.get(image)}-${occurrence}`;
}

export function AttachmentStrip({images, remove, reduced}: {
  images: Attachment[]; remove: (index: number) => void; reduced: boolean;
}) {
  const animate = !reduced && !reducedMotion() && !document.hidden;
  return <div className="attachment-strip">
    {images.map((image, index) => (
      <motion.div key={previewKey(image, index, images)} className="attachment-preview"
        layout={animate ? "position" : false} layoutDependency={index}
        initial={animate ? {opacity: 0, y: 4} : false}
        animate={{opacity: 1, y: 0}} transition={{duration: animate ? .165 : 0, ease: "easeOut"}}>
        <img src={image.url} alt={image.name} />
        <button type="button" aria-label={`Remove image ${index + 1}`} title={`Remove ${image.name}`}
          onClick={e => {
            const preview = e.currentTarget.parentElement!;
            const next = preview.nextElementSibling ?? preview.previousElementSibling;
            if (document.activeElement === e.currentTarget)
              (next?.querySelector("button") ?? preview.closest(".composer")?.querySelector<HTMLButtonElement>("[aria-label='Attach images']"))?.focus({preventScroll: true});
            remove(index);
          }}>
          <X />
        </button>
      </motion.div>
    ))}
  </div>;
}

// Browsers expose only type metadata during dragover. The existing drop handler
// owns all file reading, size checks, preview and submission.
export function useImageDrag(enabled: boolean, slots = 3) {
  const [dragging, setDragging] = useState(false);
  useEffect(() => {
    if (!enabled) {
      setDragging(false);
      return;
    }
    const clear = () => setDragging(false);
    const over = (event: DragEvent) => {
      const target = event.target;
      const files = Array.from(event.dataTransfer?.items ?? []).filter(item => item.kind === "file");
      setDragging(target instanceof Element && !!target.closest("main .body") &&
        !target.closest(".timetable-target, dialog") && files.length > 0 && files.length <= slots &&
        (files.every(item => isImageType(item.type)) ||
          (slots === 3 && files.length === 1 && ["video/mp4", "video/webm"].includes(files[0].type))));
    };
    const leave = (event: DragEvent) => { if (!event.relatedTarget) clear(); };
    document.addEventListener("dragover", over);
    document.addEventListener("dragleave", leave);
    document.addEventListener("drop", clear, true);
    document.addEventListener("dragend", clear);
    window.addEventListener("blur", clear);
    return () => {
      document.removeEventListener("dragover", over);
      document.removeEventListener("dragleave", leave);
      document.removeEventListener("drop", clear, true);
      document.removeEventListener("dragend", clear);
      window.removeEventListener("blur", clear);
    };
  }, [enabled, slots]);
  return enabled && dragging;
}
