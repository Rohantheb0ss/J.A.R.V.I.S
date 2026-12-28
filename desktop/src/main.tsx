import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { QuickAsk } from "./QuickAsk";
import "@fontsource-variable/space-grotesk";
import "./style.css";
import "./liquid-glass.css";
import "./QuickAsk.css";
const label = "__TAURI_INTERNALS__" in window ? getCurrentWindow().label : "main";
// Each WebView has its own JS heap. Keep the hidden shortcut window lightweight.
async function windowComponent() {
  switch (label) {
    case "quick": return QuickAsk;
    case "pointer": return (await import("./Guide")).Pointer;
    case "ink": return location.hash === "#pilot"
      ? (await import("./Pilot")).Pilot
      : (await import("./Ink")).InkWindow;
    case "diagram": return (await import("./Diagram")).DiagramWindow;
    default: return (await import("./App")).App;
  }
}

const root = createRoot(document.getElementById("root")!);
void windowComponent().then(
  Window => root.render(<Window />),
  () => root.render(
    <main className="overlay">
      <div role="alert">
        <h2>J.A.R.V.I.S. couldn't load this window.</h2>
        {label === "main" && <p>Quitting cancels active work and withdraws pending access.</p>}
        <footer>
          <button onClick={() => location.reload()}>Retry</button>
          {label === "main" && (
            <button onClick={() => void invoke("layout", { mode: "quit", pin: false })}>Quit</button>
          )}
        </footer>
      </div>
    </main>
  ),
);
