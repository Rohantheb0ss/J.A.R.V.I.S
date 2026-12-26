import { useEffect, useState } from "react";

const displayKey = "display.liquid-glass";
const motionQuery = "(prefers-reduced-motion: reduce)";

export function displayOptions() {
  let prefs;
  try { prefs = JSON.parse(localStorage.getItem(displayKey) || "{}"); } catch { /* defaults */ }
  return {theme: [0,1,2].includes(prefs?.theme) ? prefs.theme : 0,
    reduced: !!prefs?.reduced || !!window.matchMedia?.(motionQuery).matches};
}

// Ink, the guide and its marker run in separate WebViews from Settings.
export function useOverlayDisplay() {
  const [options, set] = useState(displayOptions);
  useEffect(() => {
    const media = window.matchMedia(motionQuery);
    const refresh = () => set(displayOptions());
    const sync = (event: StorageEvent) => {
      if (event.key === displayKey || event.key === null) refresh();
    };
    window.addEventListener("storage", sync);
    media.addEventListener?.("change", refresh);
    return () => {
      window.removeEventListener("storage", sync);
      media.removeEventListener?.("change", refresh);
    };
  }, []);
  return options;
}
