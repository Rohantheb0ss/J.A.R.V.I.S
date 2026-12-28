import { createContext, useContext, useRef, useState, useEffect, useLayoutEffect, type ReactNode } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Menu, X } from "lucide-react";
import "./sidebar.css";
import { cn } from "@/lib/utils";

// Adapted from the supplied Manu Arora sidebar for local Tauri navigation.
type SidebarState = {
  open: boolean;
  setOpen: (open: boolean) => void;
  animate: boolean;
};

const SidebarContext = createContext<SidebarState | null>(null);

export function useSidebar() {
  const state = useContext(SidebarContext);
  if (!state) throw new Error("Sidebar controls require a Sidebar provider.");
  return state;
}

export function Sidebar({ children, animate = true }: { children: ReactNode; animate?: boolean }) {
  const [open, setOpen] = useState(false);
  const [reduced, setReduced] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const change = () => setReduced(query.matches);
    query.addEventListener("change", change);
    return () => query.removeEventListener("change", change);
  }, []);
  return (
    <SidebarContext.Provider value={{ open, setOpen, animate: animate && !reduced }}>
      {children}
    </SidebarContext.Provider>
  );
}

export function SidebarBody({ children, className, quiet }: { children: ReactNode; className?: string; quiet?: boolean }) {
  const { open, setOpen, animate } = useSidebar();
  return (
    <div className="sidebar-rail relative shrink-0">
      <nav
        aria-label="Workspace"
        className={cn("sidebar-panel absolute inset-y-0 left-0 hidden flex-col overflow-hidden md:flex", className)}
        data-open={open}
        data-quiet={quiet}
        data-motion={animate}
        onMouseEnter={quiet ? undefined : () => setOpen(true)}
        onMouseMove={quiet || open ? undefined : () => setOpen(true)}
        onMouseLeave={(event) => {
          if (!event.currentTarget.querySelector(":focus-visible")) setOpen(false);
        }}
        onFocus={(event) => {
          if (event.target.matches(":focus-visible")) setOpen(true);
        }}
        onBlur={(event) => {
          if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape") setOpen(false);
        }}
      >
        {children}
      </nav>
      <MobileSidebar>{children}</MobileSidebar>
    </div>
  );
}

function MobileSidebar({ children }: { children: ReactNode }) {
  const { setOpen, animate } = useSidebar();
  const [open, setMenuOpen] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  function toggle(next: boolean) {
    setMenuOpen(next);
    setOpen(next);
  }
  useEffect(() => {
    const query = window.matchMedia("(min-width: 48rem)");
    const close = () => {
      setMenuOpen(false);
      setOpen(false);
    };
    query.addEventListener?.("change", close);
    return () => query.removeEventListener?.("change", close);
  }, [setOpen]);
  useEffect(() => {
    if (open && dialog.current && !dialog.current.open) dialog.current.showModal();
  }, [open]);
  return (
    <div className="md:hidden">
      <button type="button" aria-label="Open navigation" aria-expanded={open} onClick={() => toggle(true)}>
        <Menu />
      </button>
      <AnimatePresence>
        {open && (
          <motion.dialog
            ref={dialog}
            className="sidebar-dialog"
            aria-label="Navigation"
            initial={{ x: "-100%", opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            exit={{ x: "-100%", opacity: 0 }}
            transition={{ duration: animate ? 0.22 : 0 }}
            onCancel={(event) => {
              event.preventDefault();
              toggle(false);
            }}
            onClick={(event) => {
              if (event.target === event.currentTarget || (event.target as Element).closest("button")) toggle(false);
            }}
          >
            <nav className="sidebar-panel" aria-label="Workspace menu">
              <button type="button" aria-label="Close navigation"><X /></button>
              {children}
            </nav>
          </motion.dialog>
        )}
      </AnimatePresence>
    </div>
  );
}

export function SidebarLink({ label, icon, active, disabled, onClick, quiet, hint }: {
  quiet?: boolean;
  hint?: string;
  label: string;
  icon: ReactNode;
  active?: boolean;
  disabled?: boolean;
  onClick: () => void;
}) {
  const ref = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const button = ref.current;
    const nav = button?.closest<HTMLElement>("nav[data-open]");
    if (!active || !button || !nav) return;
    const align = () => nav.style.setProperty("--selection-y", `${button.offsetTop + button.offsetHeight / 2}px`);
    align();
    if (!window.ResizeObserver) return;
    const observer = new ResizeObserver(align);
    observer.observe(button);
    return () => observer.disconnect();
  }, [active]);
  return (
    <button
      ref={ref}
      type="button"
      title={hint || label}
      aria-label={label}
      aria-current={active}
      disabled={disabled}
      onClick={onClick}
      className="sidebar-link"
    >
      {icon}
      <span aria-hidden="true" className={quiet ? undefined : "whitespace-nowrap"}>{label}</span>
    </button>
  );
}
