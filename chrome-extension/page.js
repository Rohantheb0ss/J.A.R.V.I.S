// Chrome serializes this function into an isolated world in the approved top frame.
// All executable code is packaged with the extension. Requests are data only.
function inspectPage(request) {
    const {action, control, value} = request;
    const restricted = {status: "restricted"};
    const stale = {status: "stale"};
    // The tab could have navigated between tabs.get and injection.
    if (request.target && (request.target.origin !== location.origin || request.expectedURL !== location.href)) return stale;
    const verified = result => ({status: "verified", result});
    const sensitive = /password|passcode|passkey|two.factor|one.time|verification code|captcha|secret|authorization|bearer|api.?key|access.?token|private.?key|credit.?card|card.?number|security.?code|\b(otp|cvv|cvc|pin|iban|ssn|mfa)\b|(?:\d[ -]?){6,}|[A-Za-z0-9_-]{32,}|(?:ghp_|sk-|AIza|eyJ)[A-Za-z0-9_-]{8,}/i;
    const clean = (s, max = 96) => {
        const text = String(s || "").replace(/\s+/g, " ").trim();
        if (sensitive.test(text) || /[\u0000-\u001f\u202a-\u202e\u2066-\u2069]|https?:\/\/\S*[?#]/i.test(text)) return "";
        return text.slice(0, max).replace(/[\ud800-\udbff]$/, "");
    };
    const ordinary = url => {
        try {
            const u = new URL(url);
            return u.protocol === "https:" && !u.username && !u.password && !u.port &&
                !u.search && !u.hash && u.href.length <= 512 && !sensitive.test(decodeURIComponent(u.href)) &&
                !/\/(login|auth|sign-?in|checkout|pay|wallet|logout|reset|oauth|account)(\/|$)/i.test(u.pathname);
        } catch { return false; }
    };
    const protectedFields = 'input[type=password],input[autocomplete*=password i],input[autocomplete*=one-time-code i],input[autocomplete*="cc-" i],iframe[src*="captcha" i]';
    if (self !== top || document.querySelector(protectedFields) || sensitive.test(document.title)) return restricted;
    const source = location.origin + location.pathname;
    if (!ordinary(source) || request.source && request.source !== source) return stale;
    const visible = el => {
        if (!el || el.closest("[hidden],[aria-hidden=true],script,style,noscript,iframe,template,[inert],[contenteditable]")) return false;
        return el.checkVisibility({checkOpacity:true, checkVisibilityCSS:true}) && !!el.getClientRects().length;
    };
    const label = el => {
        const title = el.labels?.[0];
        const labelText = title && (title.querySelector("textarea,select,[contenteditable]")
            ? Array.from(title.childNodes).filter(n=>n.nodeType===3).map(n=>n.data).join(" ")
            : title.innerText);
        return clean(el.getAttribute("aria-label") || labelText ||
            (el.matches("input,textarea,select") ? el.placeholder : el.innerText) || el.title);
    };
    const describe = el => {
        if (!visible(el)) return null;
        const name = label(el);
        if (!name || sensitive.test([el.name, el.id, el.autocomplete, el.placeholder].join(" "))) return null;
        const item = {label:name, disabled:el.matches(":disabled,[aria-disabled=true]")};
        if (el.matches("a[href]")) {
            if (!ordinary(el.href)) return null;
            item.kind = "link";
            item.href = el.href;
        } else if (el.matches("button,[role=button],[role=menuitem],summary")) {
            if (el.form && el.type !== "button" || el.closest("form") && el.type !== "button") return null;
            item.kind = el.matches("summary") ? "summary" : "button";
            const flag = attr => ["true","false","mixed"].includes(el.getAttribute(attr)) ? el.getAttribute(attr) : null;
            item.expanded = el.matches("summary") ? el.parentElement.open : flag("aria-expanded");
            item.pressed = flag("aria-pressed");
        } else if (el.matches("select") && !el.multiple) {
            item.kind = "select";
            item.options = Array.from(el.options).slice(0, 16).filter(o => !o.disabled).map(o => clean(o.label)).filter(Boolean);
        } else if (el.matches("input[type=checkbox],input[type=radio]")) {
            item.kind = el.type;
            item.checked = el.checked;
        } else if (el.matches("textarea,input[type=text],input[type=search],input:not([type])") &&
            !el.readOnly && !el.value && !el.closest("form[autocomplete=on]") &&
            (!el.autocomplete || el.autocomplete === "off")) {
            item.kind = "text";
        } else return null;
        return item;
    };

    const key = "__jarvisPairedPage";
    let state = globalThis[key];
    const controls = "a[href],input,textarea,select,button,summary,[role=button],[role=menuitem]";
    if (action === "read" || action === "wait") {
        if (!state) {
            state = {revision:1, nodes:new Map(), prefix:crypto.randomUUID().slice(0,8)};
            globalThis[key] = state;
            new MutationObserver(() => {
                state.revision++;
                state.nodes.clear();
            }).observe(document.documentElement, {
                subtree:true, childList:true, characterData:true, attributes:true,
                attributeFilter:["href","hidden","disabled","aria-label","aria-expanded","aria-pressed","type","name","action"]
            });
        }
        const filter = (value || "").toLowerCase();
        const matches = text => !filter || text.toLowerCase().includes(filter);
        const result = {source, title:clean(document.title), revision:state.revision,
            headings:[], text:[], elements:[], tables:[], partial:true};
        const seen = new Set();
        const visibleText = (el, max) => {
            if (!visible(el) || el.querySelector("input,select,textarea,[contenteditable],[hidden],[aria-hidden=true]")) return "";
            return clean(el.innerText, max);
        };
        const selection = getSelection();
        if (!filter && selection && !selection.isCollapsed && selection.rangeCount === 1) {
            const node = selection.getRangeAt(0).commonAncestorContainer;
            const el = node.nodeType === 1 ? node : node.parentElement;
            if (visible(el) && !el.closest("form,input,select,textarea") &&
                !el.querySelector("form,input,select,textarea,[hidden],[aria-hidden=true]")) {
                result.selection = clean(selection.toString(), 320);
            }
        }
        const current = globalThis.navigation?.currentEntry?.index;
        if (current >= 0) {
            for (const [direction, delta] of [["back",-1],["forward",1]]) {
                const entry = navigation.entries()[current + delta];
                if (entry?.url && ordinary(entry.url) && new URL(entry.url).origin === location.origin)
                    result[direction] = entry.url;
            }
        }
        const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT);
        let count = 0;
        let bytes = 0;
        const append = (array, item) => {
            const n = new TextEncoder().encode(JSON.stringify(item)).length;
            if (bytes + n > 7600) return false;
            bytes += n;
            array.push(item);
            return true;
        };
        const viewport = !filter && scrollY > 0;
        for (let el = walker.nextNode(); el && count++ < 6000; el = walker.nextNode()) {
            if (!el.matches(controls + ",h1,h2,h3,h4,p,li,blockquote,pre,table,[itemprop=price],[role=heading],[role=status]")) continue;
            if (viewport) {
                const box = el.getBoundingClientRect();
                if (box.bottom <= 0 || box.top >= innerHeight) continue;
            }
            if (el.matches(controls)) {
                if (result.elements.length >= 24) continue;
                const info = describe(el);
                if (!info || !matches(info.label + " " + (info.href || "") + " " + (info.options || []).join(" "))) continue;
                const ref = state.prefix + "-" + state.revision + "-" + count;
                if (append(result.elements, {...info,ref})) {
                    state.nodes.delete(ref);
                    state.nodes.set(ref, el);
                }
            } else if (el.matches("table") && result.tables.length < 3 && visible(el)) {
                const rows = [];
                for (let i = 0; i < Math.min(el.rows.length,40); i++) {
                    const row = el.rows[i];
                    const cells = Array.from(row.cells).slice(0,8).map(c => visibleText(c,64));
                    if (cells.some(Boolean) && (!i || matches(cells.join(" ")))) rows.push(cells);
                    if (rows.length === 10) break;
                }
                if (rows.length && (!filter || matches(JSON.stringify(rows)))) append(result.tables,rows);
            } else {
                const heading = el.matches("h1,h2,h3,h4,[role=heading]");
                const list = heading ? result.headings : result.text;
                if (list.length >= (heading ? 10 : 14)) continue;
                const limit = heading ? 96 : 240;
                const excerpt = visibleText(el, filter ? 2400 : limit);
                const at = filter ? excerpt.toLowerCase().indexOf(filter) : 0;
                if (at < 0) continue;
                const start = Math.max(0, at - Math.min(50, Math.max(0, limit - filter.length)));
                const line = clean(excerpt.slice(start), limit);
                if (line && matches(line) && !seen.has(line) && append(list,line)) seen.add(line);
            }
        }
        while (state.nodes.size > 128) state.nodes.delete(state.nodes.keys().next().value);
        if (action === "wait" && ![result.headings,result.elements,result.text,result.tables].some(a=>a.length))
            return {status:"missing"};
        return verified(result);
    }
    const staleControl = () => {
        if (action !== "click" || control?.kind !== "link" || !ordinary(control.href)) return stale;
        const refreshed = inspectPage({...request, action:"read", value:control.href}).result;
        const matches = refreshed?.elements.filter(item=>item.href===control.href &&
            item.kind==="link" && item.label===control.label && !item.disabled);
        if (matches?.length !== 1) return stale;
        return {status:"stale", recovery:{source, revision:refreshed.revision, elements:matches}};
    };
    if (action === "pointer_result") {
        // A real click may already have invalidated the DOM revision. Only the
        // same, still connected node can confirm a change. This is read-only.
        const pending = state?.pointer;
        if (!pending || pending.ref !== control?.ref || pending.revision !== request.revision) return stale;
        delete state.pointer;
        const el = pending.node.deref();
        const after = el?.isConnected && describe(el);
        if (!after || after.disabled || after.kind !== control.kind || after.label !== control.label)
            return {status:"unknown"};
        const changed = after.checked != null ? after.checked !== control.checked && after.checked === (value === "true") :
            after.expanded != null && after.expanded !== control.expanded ||
            after.pressed != null && after.pressed !== control.pressed;
        return changed ? verified({kind:after.kind,label:after.label,matched:true,
            expanded:after.expanded,pressed:after.pressed}) : {status:"unknown"};
    }
    if (!state || state.revision !== request.revision) return staleControl();
    if (action === "scroll") {
        const from = scrollY;
        scrollBy({top:(value === "down" ? 1 : -1) * innerHeight * 0.82, behavior:"instant"});
        return from !== scrollY ? verified({from,to:scrollY}) : {status:"boundary"};
    }
    if (action === "back" || action === "forward") {
        const entry = navigation.entries()[navigation.currentEntry.index + (action === "back" ? -1 : 1)];
        if (!entry || !ordinary(entry.url) || entry.url !== request.destination) return stale;
        navigation.traverseTo(entry.key);
        return {status:"started"};
    }
    if (action === "reload" || action === "navigate") {
        if (action === "navigate" && !ordinary(value)) return restricted;
        if (action === "reload") location.reload();
        else location.assign(value);
        return {status:"started"};
    }
    if (action === "close") return verified({ready:true});
    const el = state.nodes.get(control?.ref);
    const info = el?.isConnected && describe(el);
    if (!info || info.disabled || JSON.stringify(Object.entries(info).sort()) !==
        JSON.stringify(Object.entries(control).filter(([k]) => k !== "ref").sort())) return staleControl();
    if (action === "download" && info.kind === "link" && /\.pdf$/i.test(info.href))
        return verified({ready:true});
    if (info.kind === "link" && (el.hasAttribute("download") ||
        /\.(pdf|zip|exe|msi|dmg|rar|cmd|bat|docx?|xlsx?|pptx?)$/i.test(info.href))) return restricted;
    if (action === "pointer_probe") {
        const eligible = info.kind === "link" ? !el.hasAttribute("ping") &&
            (!el.target || el.target === "_self") && !document.querySelector("base[target]") :
            info.kind === "checkbox" || info.kind === "radio" ? ["true","false"].includes(value) &&
            info.checked !== (value === "true") && (info.kind !== "radio" || value === "true") :
            info.expanded != null || info.pressed != null;
        if (!eligible || globalThis.visualViewport?.scale !== 1) return restricted;
        const box = el.getBoundingClientRect();
        const x = (box.left + box.right)/2, y = (box.top + box.bottom)/2;
        if (!(x >= 0 && x < innerWidth && y >= 0 && y < innerHeight) ||
            document.elementFromPoint(x,y)?.closest(controls) !== el) return stale;
        if (info.kind !== "link")
            state.pointer = {ref:control.ref, revision:state.revision, node:new WeakRef(el)};
        return verified({viewport:[x,y,innerWidth,innerHeight].map(n=>Math.round(n*devicePixelRatio))});
    }
    if (action === "click" && info.kind === "link") {
        location.assign(info.href);
        return {status:"started"};
    }
    if (action === "click" && ["button","summary"].includes(info.kind)) {
        if (info.expanded == null && info.pressed == null) return restricted;
        el.click();
    } else if (action === "fill" && info.kind === "text" && clean(value,512) === value) {
        el.value = value;
        el.dispatchEvent(new Event("input",{bubbles:true}));
    } else if (action === "check" && ["radio","checkbox"].includes(info.kind) && ["true","false"].includes(value)) {
        if (el.checked !== (value === "true")) el.click();
    } else if (action === "select" && info.kind === "select" && info.options.includes(value)) {
        const choices = Array.from(el.options).filter(o => o.label === value && !o.matches(":disabled"));
        if (choices.length !== 1) return restricted;
        el.selectedIndex = choices[0].index;
        el.dispatchEvent(new Event("input",{bubbles:true}));
        el.dispatchEvent(new Event("change",{bubbles:true}));
    } else return restricted;
    state.nodes.clear();
    return new Promise(resolve => setTimeout(() => {
        if (!el.isConnected || location.origin + location.pathname !== source) return resolve({status:"unknown"});
        const after = describe(el);
        const ok = action === "fill" ? el.value === value :
            action === "check" ? el.checked === (value === "true") :
            action === "select" ? el.selectedOptions[0]?.label === value :
            after && (after.expanded !== info.expanded || after.pressed !== info.pressed);
        resolve(ok ? verified({kind:info.kind, label:info.label, matched:true,
            expanded:after?.expanded, pressed:after?.pressed}) : {status:"unknown"});
    },150));
}
