function (query, fixture) {
    const clean = (value, limit) => {
        const text = String(value ?? "").replace(/\s+/g, " ").trim().slice(0, limit);
        return text.replace(/[\uD800-\uDBFF]$/, "");
    };
    const wanted = String(query ?? "").toLowerCase();
    const matches = (value) => !wanted || value.toLowerCase().includes(wanted);
    const visible = (node) => {
        if (node.closest("[hidden], [aria-hidden='true'], script, style, template, noscript, iframe")) return false;
        for (let current = node; current; current = current.parentElement) {
            const style = getComputedStyle(current);
            if (style.visibility !== "visible" || style.display === "none" || style.opacity === "0") return false;
        }
        return node.getClientRects().length > 0;
    };
    function collect(selector, limit, project) {
        const out = [];
        let seen = 0;
        for (const node of document.querySelectorAll(selector)) {
            if (++seen > 1200 || out.length >= limit) break;
            if (!visible(node)) continue;
            const item = project(node);
            if (item != null) out.push(item);
        }
        return out;
    }
    const name = (node) => {
        const label = [...(node.labels ?? [])].map((label) => label.innerText).join(" ");
        return clean(node.getAttribute("aria-label") || label || node.innerText || node.getAttribute("placeholder"), 96);
    };
    const controls = [];
    globalThis.jarvisFixtureNodes = [];
    for (const node of document.querySelectorAll("input, textarea, select, button, summary")) {
        if (controls.length >= 12) break;
        const type = (node.getAttribute("type") || "").toLowerCase();
        if (!visible(node) || ["password", "hidden", "file"].includes(type)) continue;
        const label = name(node);
        if (!matches(label)) continue;
        const role = node.tagName === "INPUT" ? type || "text" : node.tagName.toLowerCase();
        const disabled = Boolean(node.matches(":disabled, [aria-disabled='true']"));
        const item = {label, role, disabled, required: Boolean(node.required)};
        if (node.tagName === "SELECT") {
            item.options = Array.from(node.options).slice(0, 8).map((option) => clean(option.label, 72));
        }
        if (fixture) globalThis.jarvisFixtureNodes.push(node);
        controls.push(item);
    }
    const text = (node, limit) => {
        const value = clean(node.innerText, limit);
        return value && matches(value) ? value : null;
    };
    const content = "p,li,blockquote,pre";
    const primary = collect("main :is(" + content + "),article :is(" + content + ")", 18, (node) => text(node, 260));
    return {
        title: clean(document.title, 140),
        headings: collect("h1,h2,h3,h4,h5,h6", 12, (node) => text(node, 130)),
        text: primary.length ? primary : collect(content, 18, (node) => text(node, 260)),
        links: collect("a[href]", 12, (node) => {
            const label = text(node, 100);
            return label && node.href.length <= 650 ? {label, href: node.href} : null;
        }),
        tables: collect("table", 2, (node) => {
            if (!matches(clean(node.innerText, 600))) return null;
            return Array.from(node.rows).slice(0, 5).filter(visible).map((row) =>
                Array.from(row.cells).slice(0, 5).filter(visible).map((cell) => clean(cell.innerText, 72)));
        }),
        controls,
        bounded: true,
        top_frame_only: true
    };
}
