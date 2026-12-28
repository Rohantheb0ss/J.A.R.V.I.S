import { memo, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Check, Copy, AlertCircle, ArrowUpRight } from "lucide-react";
import "./Chat.css";
import type { Element } from "hast";
import { parseChart, tableChart } from "./chartData";
import { InteractiveChart } from "./InteractiveChart";
import { Fragment, jsx, jsxs } from "react/jsx-runtime";
import Markdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { toJsxRuntime } from "hast-util-to-jsx-runtime";
import { refractor } from "refractor/core";
import rust from "refractor/rust";
import typescript from "refractor/typescript";
import python from "refractor/python";
import powershell from "refractor/powershell";
import bash from "refractor/bash";
import json from "refractor/json";

for (const grammar of [rust, typescript, python, powershell, bash, json]) {
  refractor.register(grammar);
}

function webUrl(value: string) {
  if (!/^https?:\/\//i.test(value)) return "";
  try {
    const url = new URL(value);
    if (
      url.username ||
      url.password ||
      /(^|\.)localhost\.?$/.test(url.hostname)
    )
      return "";
    return url.href;
  } catch {
    return "";
  }
}

function highlight(source: string, language: string) {
  if (source.length > 16384 || !refractor.registered(language)) return source;
  try {
    return toJsxRuntime(refractor.highlight(source, language), {
      Fragment,
      jsx,
      jsxs,
    });
  } catch {
    return source;
  }
}

function CodeBlock({ source, language }: { source: string; language: string }) {
  const [label, setLabel] = useState("Copy code");
  const content = useMemo(
    () => highlight(source, language),
    [source, language],
  );
  useEffect(() => {
    if (label !== "Copied") return;
    const timer = window.setTimeout(() => setLabel("Copy code"), 1600);
    return () => window.clearTimeout(timer);
  }, [label]);
  async function copy() {
    if (label === "Copying") return;
    setLabel("Copying");
    try {
      await navigator.clipboard.writeText(source);
      setLabel("Copied");
    } catch {
      setLabel("Copy failed");
    }
  }
  return (
    <div className="code-block">
      <div>
        <span>{language || "Code"}</span>
        <button type="button" onClick={copy} aria-live="polite" aria-busy={label === "Copying"}
          title={label === "Copy failed" ? "Copy failed · retry" : label}>
          {label === "Copied" ? <Check /> : label === "Copy failed" ? <AlertCircle /> : <Copy />}
          {label}
        </button>
      </div>
      <pre tabIndex={0}>
        <code>{content}</code>
      </pre>
    </div>
  );
}

function updateEdges(box: HTMLDivElement) {
  const overflow = box.scrollWidth - box.clientWidth;
  box.toggleAttribute("data-more-left", overflow > 1 && box.scrollLeft > 1);
  box.toggleAttribute("data-more-right", box.scrollLeft < overflow - 1);
}

function ScrollTable({ children }: { children?: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const box = ref.current!;
    updateEdges(box);
    if (!window.ResizeObserver) return;
    const observer = new ResizeObserver(() => updateEdges(box));
    observer.observe(box);
    observer.observe(box.firstElementChild!);
    return () => observer.disconnect();
  }, []);
  return (
    <div ref={ref} className="table-scroll" tabIndex={0} onScroll={e => updateEdges(e.currentTarget)}>
      <table>{children}</table>
    </div>
  );
}

const shared: Components = {
  a: ({ href, children }) =>
    href ? (
      <a href={href} target="_blank" rel="noopener noreferrer">
        {children}<ArrowUpRight aria-hidden="true"/>
      </a>
    ) : (
      <>{children}</>
    ),
  img: ({ alt }) => <>{alt}</>,
  table: ScrollTable,
};
// Only plain, rectangular numeric tables qualify. Never infer a missing
// value from prose or discard a non-numeric column to make a chart.
function numericTable(table:Element) {
  const elements=(node:Element)=>node.children.filter((c):c is Element=>c.type==="element");
  const rows=elements(table).flatMap(elements);
  if(rows.length>1025) return null;
  const cells:string[][]=[];
  for(const row of rows) {
    const values:string[]=[];
    for(const cell of elements(row)) {
      if(cell.children.some(n=>n.type!=="text")) return null;
      values.push(cell.children.map(n=>n.type==="text"?n.value:"").join("").trim());
    }
    cells.push(values);
  }
  return tableChart(cells);
}

const complete: Components = {
  ...shared,
  table({node,children}) {
    const chart=node && numericTable(node);
    const table=<ScrollTable>{children}</ScrollTable>;
    return chart?<InteractiveChart key={JSON.stringify(chart)} chart={chart} table={table}/>:table;
  },
  pre({ node, children }) {
    const code = node?.children[0];
    if (code?.type !== "element" || code.tagName !== "code")
      return <pre>{children}</pre>;
    const text = code.children[0];
    const source = text?.type === "text" ? text.value.replace(/\n$/, "") : "";
    const language =
      /language-([\w+-]+)/.exec(String(code.properties.className))?.[1] ?? "";
    if(language.toLowerCase()==="chart") {
      const chart=parseChart(source);
      if(chart) return <InteractiveChart key={source} chart={chart}/>;
    }
    return (
      <CodeBlock
        key={source}
        language={language.toLowerCase()}
        source={source}
      />
    );
  },
};

const pilotComponents:Components={...complete,a:({children})=><>{children}</>};

export function PilotReply({text}:{text:string}) {
  if (!/(?:^|\n)\s*(?:```|~~~)chart\s*\n|\|[^\n]*\n\s*\|?\s*:?-{2,}/i.test(text))
    return <p aria-live="polite">{text}</p>;
  return <div className="markdown"><Markdown skipHtml remarkPlugins={[remarkGfm]}
    urlTransform={()=>""} components={pilotComponents}>{text}</Markdown></div>;
}

const Body = memo(function Body({
  text,
  draft,
}: {
  text: string;
  draft: boolean;
}) {
  return (
    <div className="markdown">
      <Markdown
        skipHtml
        remarkPlugins={[remarkGfm]}
        urlTransform={webUrl}
        components={draft ? shared : complete}
      >
        {text}
      </Markdown>
    </div>
  );
});

export function ResponseMarkdown({
  text,
  draft = false,
}: {
  text: string;
  draft?: boolean;
}) {
  // Coalesce provisional renders without delaying a final answer.
  const deferred = useDeferredValue(text);
  return <Body text={draft ? deferred : text} draft={draft} />;
}
