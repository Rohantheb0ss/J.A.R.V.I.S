import { createRoot } from "react-dom/client";
import { App } from "./App";
import { InkWindow } from "./Ink";
import { Pointer } from "./Guide";
import { DiagramWindow } from "./Diagram";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { QuickAsk } from "./QuickAsk";
import "@fontsource-variable/space-grotesk";
import "./style.css";
import "./liquid-glass.css";
import "./QuickAsk.css";
const label = "__TAURI_INTERNALS__" in window ? getCurrentWindow().label : "main";
createRoot(document.getElementById("root")!).render(
  label === "pointer" ? <Pointer/> : label === "ink" ? <InkWindow/> : label === "diagram" ? <DiagramWindow/> : label === "quick" ? <QuickAsk/> : <App />,
);
