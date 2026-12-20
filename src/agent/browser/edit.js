function (index, action, value) {
    const node = globalThis.jarvisFixtureNodes?.[index];
    if (!node || !node.isConnected || node.ownerDocument !== document) return "stale";
    if (node.matches(":disabled, [aria-disabled='true']") || node.closest("[hidden], [aria-hidden='true']")
        || !node.getClientRects().length) return "unavailable";
    for (let current = node; current; current = current.parentElement) {
        const style = getComputedStyle(current);
        if (style.visibility !== "visible" || style.display === "none" || style.opacity === "0") return "unavailable";
    }
    const text = node.matches("textarea, input:not([type]), input[type=text]");
    if (action === "fill" && text && !node.readOnly && typeof value === "string") {
        node.value = value;
        node.dispatchEvent(new Event("input", {bubbles: true}));
        return node.isConnected && node.value === value ? "verified" : "unknown";
    }
    if (action === "select" && node.matches("select")) {
        const choices = Array.from(node.options).filter((option) => option.label === value && !option.matches(":disabled"));
        if (choices.length !== 1) return "unavailable";
        node.selectedIndex = choices[0].index;
        node.dispatchEvent(new Event("change", {bubbles: true}));
        return node.isConnected && node.selectedIndex === choices[0].index ? "verified" : "unknown";
    }
    if (action === "check" && node.matches("input[type=checkbox]") && ["true", "false"].includes(value)) {
        node.checked = value === "true";
        node.dispatchEvent(new Event("change", {bubbles: true}));
        return node.isConnected && node.checked === (value === "true") ? "verified" : "unknown";
    }
    if (action === "click" && value === null && node.matches("summary")) {
        const parent = node.closest("details");
        if (!parent) return "unavailable";
        const before = parent.open;
        node.click();
        return parent.open !== before ? "verified" : "unknown";
    }
    if (action === "scroll" && value === null) {
        node.scrollIntoView({block: "center", behavior: "instant"});
        const bounds = node.getBoundingClientRect();
        return bounds.bottom > 0 && bounds.top < innerHeight ? "verified" : "unknown";
    }
    return "unsupported";
}
