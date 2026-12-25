import { memo, useDeferredValue, useMemo, useState } from "react";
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
  async function copy() {
    try {
      await navigator.clipboard.writeText(source);
      setLabel("Copied");
    } catch {
      setLabel("Copy failed · retry");
    }
  }
  return (
    <div className="code-block">
      <div>
        <span>{language || "Code"}</span>
        <button onClick={copy}>{label}</button>
      </div>
      <pre>
        <code>{content}</code>
      </pre>
    </div>
  );
}

const shared: Components = {
  a: ({ href, children }) =>
    href ? (
      <a href={href} target="_blank" rel="noopener noreferrer">
        {children}
      </a>
    ) : (
      <>{children}</>
    ),
  img: ({ alt }) => <>{alt}</>,
  table: ({ children }) => (
    <div className="table-scroll" tabIndex={0}>
      <table>{children}</table>
    </div>
  ),
};
const complete: Components = {
  ...shared,
  pre({ node, children }) {
    const code = node?.children[0];
    if (code?.type !== "element" || code.tagName !== "code")
      return <pre>{children}</pre>;
    const text = code.children[0];
    const source = text?.type === "text" ? text.value.replace(/\n$/, "") : "";
    const language =
      /language-([\w+-]+)/.exec(String(code.properties.className))?.[1] ?? "";
    return (
      <CodeBlock
        key={source}
        language={language.toLowerCase()}
        source={source}
      />
    );
  },
};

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
