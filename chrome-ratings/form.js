// Runs in Chrome's isolated world on the single document chosen with the toolbar.
async function rateForm(label, ticket, apply) {
    const clean = s => (s || "").replace(/\s+/g," ").trim();
    const key = s => clean(s).toLowerCase();
    const safe = s => s.length <= 220 && !/[\u200b-\u200f\u202a-\u202e\u2066-\u2069]|password|passcode|one.time code|captcha|sign.in|consent|agree to|payment|credit card|verify your/i.test(s);
    const visible = el => el && !el.closest('[hidden],[inert],[aria-hidden=true]') &&
        el.getClientRects().length > 0 && el.checkVisibility({checkOpacity:true,checkVisibilityCSS:true});
    const blocked = el => el.matches(":disabled,[disabled]") ||
        el.closest('[aria-disabled=true],a,button,[role=button],[role=link],[contenteditable=true]');
    const named = el => {
        const ids = clean(el.getAttribute("aria-labelledby")).split(" ").slice(0,6);
        return clean(ids.map(id => id && document.getElementById(id)?.innerText).join(" ")) ||
            clean(el.getAttribute("aria-label")) || clean(el.labels?.[0]?.innerText);
    };
    const scale = ["very poor","poor","fair","average","good","very good","excellent"];
    const eligible = () => window === top && location.protocol === "https:" &&
        document.visibilityState === "visible" && safe(document.title) &&
        !/^(accounts|login|auth|passwords|pay)\./i.test(location.hostname) &&
        !document.querySelector('input[type=password],[autocomplete*=password],[autocomplete=one-time-code],[autocomplete^=cc-],iframe[src*="captcha" i]');
    const stale = {error:"The form changed or expired. Review the page before starting again."};
    function scan() {
        if (!eligible() || !scale.includes(key(label))) return {error:"Use a visible HTTPS questionnaire without sign-in, payment or verification fields."};
        const nodes = document.querySelectorAll('input[type=radio],[role=radio],select:not([multiple])');
        if (nodes.length > 500) return {error:"Too many controls to review safely."};
        const groups = new Map();
        for (const el of nodes) {
            const select = el.tagName === "SELECT";
            const native = el.matches("input[type=radio]");
            const group = select ? el : native ? el.form || document : el.closest('[role=radiogroup]');
            if (!group || (native && !el.name)) continue;
            if (!groups.has(group)) groups.set(group,new Map());
            const byName = groups.get(group);
            const name = native ? el.name : "";
            if (!byName.has(name)) byName.set(name,[]);
            byName.get(name).push(el);
        }
        const rows = [];
        let skipped = 0;
        for (const [group,byName] of groups) for (const controls of byName.values()) {
            const el = controls[0];
            const select = el.tagName === "SELECT";
            const native = el.matches("input[type=radio]");
            const choices = select ? Array.from(el.options) : controls;
            if (choices.length < 2 || choices.length > 15) { skipped++; continue; }
            const row = el.closest("tr,[role=row]");
            const heading = row?.querySelector("th[scope=row],[role=rowheader],th:first-child,td:first-child");
            const section = el.closest("fieldset,[role=radiogroup],[role=listitem]");
            const title = clean(heading?.innerText) || (select ? named(el) : !native ? named(group) : "") ||
                clean(section?.querySelector("legend,[role=heading]")?.innerText) || (section && named(section));
            const labels = choices.map(c => {
                if (select) return clean(c.label);
                const cell = c.closest("td");
                const header = cell?.closest("table")?.rows[0]?.cells[cell.cellIndex];
                return named(c) || clean(c.innerText) || (header?.tagName === "TH" && clean(header.innerText)) || "";
            });
            const matches = labels.map(key);
            const i = matches.indexOf(key(label));
            const target = select ? el : choices[i];
            const checked = c => native ? c.checked : c.getAttribute("aria-checked") === "true";
            const answered = select ? el.value !== "" : choices.some(checked);
            if (!title || !safe(title) || i < 0 || i !== matches.lastIndexOf(key(label)) ||
                !matches.some(s=>s!==key(label) && scale.includes(s)) ||
                labels.some(s=>!safe(s)) || answered || !visible(target) || blocked(target) ||
                (select && (choices[i].matches(":disabled,[hidden]") || choices[i].value === "")) ||
                (!native && !select && (!target.matches("div,span") || choices.some(c=>c.getAttribute("aria-checked")!=="false")))) {
                skipped++;
                continue;
            }
            rows.push({title, target, choices, i, select, native, labels, checked,
                signature:JSON.stringify([title,labels,choices.map(c=>c.value),el.name])});
        }
        if (rows.length > 50) return {error:"More than 50 matches. Please fill this section manually."};
        // Different native radio names can share one form. Preserve visual review order.
        rows.sort((a,b)=>a.target.compareDocumentPosition(b.target) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1);
        return {rows,skipped};
    }
    const saved = globalThis.jarvisRatingPreview;
    delete globalThis.jarvisRatingPreview;
    if (!apply) {
        const result = scan();
        if (result.error) return result;
        const preview = {ticket,label,href:location.href,rows:result.rows,until:Date.now()+120000};
        if (result.rows.length) {
            globalThis.jarvisRatingPreview = preview;
            setTimeout(()=>{ if (globalThis.jarvisRatingPreview === preview) delete globalThis.jarvisRatingPreview; },120000);
        }
        return {titles:result.rows.map(r=>r.title),skipped:result.skipped};
    }
    if (!saved || !saved.rows.length || saved.ticket !== ticket || saved.label !== label) return stale;
    const current = () => eligible() && saved.href === location.href && Date.now() < saved.until;
    const same = (a,b) => b && a.target === b.target && a.signature === b.signature && a.i === b.i &&
        a.choices.every((c,i)=>c===b.choices[i]);
    const matches = rows => {
        if (!current()) return false;
        const fresh = scan().rows;
        return fresh && fresh.length === rows.length && rows.every((r,i)=>same(r,fresh[i]));
    };
    const selected = r => r.target.isConnected && visible(r.target) && (r.select ?
        r.target.selectedOptions[0] === r.choices[r.i] : r.checked(r.target));
    const rows = saved.rows;
    for (let i=0;i<rows.length;i++) {
        if (!matches(rows.slice(i)) || !rows.slice(0,i).every(selected)) {
            return i === 0 ? stale : {error:"Stopped after a change. Some answers may have been saved. Check the form."};
        }
        const {target,select,i:index} = rows[i];
        if (select) {
            target.selectedIndex = index;
            target.dispatchEvent(new Event("input",{bubbles:true}));
            target.dispatchEvent(new Event("change",{bubbles:true}));
        } else {
            target.click();
        }
        await new Promise(resolve=>setTimeout(resolve,40));
        if (!current() || !selected(rows[i])) return {error:"Could not verify a selection. Stopped. Check for partial changes."};
    }
    return rows.every(selected) ? {count:rows.length} : {error:"Some selections changed. Check the form."};
}
