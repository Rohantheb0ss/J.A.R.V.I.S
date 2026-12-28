import { useLayoutEffect, useRef, useState, type RefObject } from "react";

const motion = "(prefers-reduced-motion: reduce)";

function inset(pane: HTMLElement) {
  return parseFloat(getComputedStyle(pane).scrollPaddingTop) || 14;
}

export function useSectionNav(article: RefObject<HTMLElement | null>, page: "Settings" | "Tools" | null, reduced: boolean) {
  const [active, setActive] = useState("");
  const target = useRef<{ top: number; reached: boolean } | null>(null);

  function navigate(id: string, focusHeading = false) {
    const pane = article.current;
    const section = document.getElementById(id);
    if (!page || !pane || !section || !pane.contains(section)) return;
    const heading = section.querySelector("h3") ?? section;
    if (focusHeading) {
      const destination = section.hasAttribute("tabindex") ? section : heading;
      destination.tabIndex = -1;
      destination.focus({ preventScroll: true });
    }
    const offset = heading.getBoundingClientRect().top - pane.getBoundingClientRect().top - inset(pane);
    const top = Math.max(0, Math.min(pane.scrollTop + offset, pane.scrollHeight - pane.clientHeight));
    const stationary = Math.abs(top - pane.scrollTop) < 1;
    const instant = reduced || window.matchMedia?.(motion).matches || stationary;
    // Instant scrolling also posts a scroll event. Several headings can share
    // the last reachable offset, so keep the selected link through that event.
    target.current = { top, reached: stationary };
    setActive(id);
    pane.scrollTo?.({ top, behavior: instant ? "instant" : "smooth" });
  }

  useLayoutEffect(() => {
    const pane = article.current;
    const nav = pane?.parentElement?.querySelector<HTMLElement>(".section-index");
    if (!page || !pane || !nav) return;
    // Tools adds links when its status arrives, so read the current list.
    const links = () => nav.querySelectorAll<HTMLButtonElement>("[data-section]");
    const sync = () => {
      if (target.current) {
        const end = Math.min(target.current.top, pane.scrollHeight - pane.clientHeight);
        // A smooth scroll can emit several final events within one CSS pixel.
        // Keep the chosen link until the pane actually leaves that position.
        if (Math.abs(pane.scrollTop - end) <= 1) {
          target.current.reached = true;
          return;
        }
        if (!target.current.reached) return;
        target.current = null;
      }
      const line = pane.getBoundingClientRect().top + inset(pane) + 2;
      const buttons = links();
      if (!buttons.length) return;
      let current = buttons[0].dataset.section!;
      if (pane.scrollTop > 0 && pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 1) {
        current = buttons[buttons.length - 1].dataset.section!;
      } else {
        for (const button of buttons) {
          const section = document.getElementById(button.dataset.section!);
          if (section && (section.querySelector("h3") ?? section).getBoundingClientRect().top <= line)
            current = section.id;
        }
      }
      setActive(current);
    };
    const interrupt = () => {
      const pending = target.current;
      target.current = null;
      if (!pending || pending.reached) return;
      pane.scrollTo?.({ top:pane.scrollTop, behavior:"instant" });
      sync();
    };
    const keyboard = (event: KeyboardEvent) => {
      if (event.altKey || event.ctrlKey || event.metaKey || event.defaultPrevented) return;
      const onNav = nav.contains(event.target as Node);
      if (event.target instanceof Element && event.target.closest("input,textarea,select,[contenteditable]")) return;
      const distances:Record<string,number> = {PageUp:-pane.clientHeight,PageDown:pane.clientHeight,
        ArrowUp:-48,ArrowDown:48,Home:-pane.scrollHeight,End:pane.scrollHeight};
      const delta = distances[event.key];
      if (typeof delta !== "number" && !(event.key === " " && event.target === pane)) return;
      interrupt();
      if (onNav) {
        event.preventDefault();
        pane.scrollBy({top:delta, behavior:"instant"});
      }
    };
    const preference = window.matchMedia?.(motion);
    const settle = () => {
      if (target.current && !target.current.reached) {
        pane.scrollTo?.({ top: target.current.top, behavior: "instant" });
      }
    };
    setActive(links()[0]?.dataset.section ?? "");
    pane.addEventListener("scroll", sync);
    pane.addEventListener("wheel", interrupt, { passive: true });
    pane.addEventListener("touchstart", interrupt, { passive: true });
    pane.addEventListener("pointerdown", interrupt);
    pane.addEventListener("keydown", keyboard);
    nav.addEventListener("keydown", keyboard);
    preference?.addEventListener?.("change",settle);
    return () => {
      target.current = null;
      pane.removeEventListener("scroll", sync);
      pane.removeEventListener("wheel", interrupt);
      pane.removeEventListener("touchstart", interrupt);
      pane.removeEventListener("pointerdown", interrupt);
      pane.removeEventListener("keydown", keyboard);
      nav.removeEventListener("keydown", keyboard);
      preference?.removeEventListener?.("change",settle);
    };
  }, [article, page]);

  return {navigate, link: (id:string) => ({
    "data-section":id, "aria-current":active === id ? "location" as const : undefined,
    onClick:()=>navigate(id),
  })};
}
