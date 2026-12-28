importScripts("page.js");

let paired;
let ready = false;
// The paired extension cannot run in Incognito. Only release a short-lived
// scale label to the separate toolbar popup, never browser or profile data.
let rating;
const ratingsId = "pelpfilebddmhhieemoomjfbcocmddam";
chrome.runtime.onMessageExternal.addListener((message,sender,respond)=>{
    if (sender.id !== ratingsId || sender.url !== "chrome-extension://" + ratingsId + "/ratings.html") return;
    if (!ready || !paired || !rating || rating.port !== paired || Date.now() >= rating.until) {
        rating = null;
        return respond(null);
    }
    if (message?.action === "review") return respond({label:rating.label, id:rating.id});
    if (message?.action !== "consume" || message.id !== rating.id) return respond(null);
    const label = rating.label;
    rating = null;
    respond({label});
});
let nextTab = 1;
let nextWindow = 1;
const tabs = new Map();
const windows = new Map();
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const verified = result => ({status:"verified", result});
const stale = {status:"stale"};
const unknown = {status:"unknown"};
const restricted = {status:"restricted"};
const secret = /password|passkey|passcode|secret|captcha|one.time|verification code|bearer|payment|checkout|credit card|sign.in|log.in|(?:\d[ -]?){6,}|[a-z0-9_-]{32,}|[^\s@]+@[^\s@]+/i;

function originOf(tab) {
    if (!tab || tab.incognito || tab.discarded || tab.pendingUrl || !tab.url) return null;
    try {
        const u = new URL(tab.url);
        if (u.protocol !== "https:" || u.username || u.password || u.port ||
            !/^(?:[a-z0-9-]+\.)+[a-z]{2,}$/i.test(u.hostname) ||
            /\.(?:local|internal|localhost|test|invalid|onion|home)$/i.test(u.hostname) ||
            /^(?:accounts\.|login\.|auth\.|passwords\.|pay\.)/i.test(u.hostname) ||
            secret.test(decodeURIComponent(u.hostname + u.pathname)) || secret.test(tab.title || "") ||
            /\/(oauth|auth|login|signin|account|logout|mfa|reset|wallet|pay)(\/|$)/i.test(u.pathname) ||
            Array.from(u.searchParams.keys()).some(k=>/auth|code|token|password|key|signature|session/i.test(k))) return null;
        return u.origin;
    } catch { return null; }
}

function describeTab(tab, focused) {
    const origin = originOf(tab);
    if (!origin) return null;
    if (!windows.has(tab.windowId)) windows.set(tab.windowId,"w" + nextWindow++);
    let state = tabs.get(tab.id);
    if (!state) {
        state = {tab:"t" + nextTab++, revision:1};
        tabs.set(tab.id,state);
    }
    if (state.url !== tab.url || state.windowId !== tab.windowId) state.revision++;
    state.url = tab.url;
    state.windowId = tab.windowId;
    return {tab:state.tab, window:windows.get(tab.windowId), revision:state.revision,
        active:tab.active === true, focused:focused === tab.windowId, origin,
        title:(tab.title || "").replace(/[\u0000-\u001f\u202a-\u202e\u2066-\u2069]/g," ").slice(0,90)};
}

async function listing(port) {
    const last = await chrome.windows.getLastFocused({windowTypes:["normal"]}).catch(()=>null);
    if (paired !== port) return unknown;
    const focused = last?.id;
    const all = await chrome.tabs.query({windowType:"normal"});
    if (paired !== port) return unknown;
    const rows = [];
    let partial = false;
    all.sort((a,b)=>Number(b.active && b.windowId===focused) - Number(a.active && a.windowId===focused));
    for (const tab of all) {
        const row = describeTab(tab,focused);
        if (!row) continue;
        if (rows.length === 32 || new TextEncoder().encode(JSON.stringify([...rows,row])).length > 11000) {
            partial = true;
            break;
        }
        rows.push(row);
    }
    const activeCandidates = all.filter(tab=>tab.windowId===focused && tab.active);
    const active = activeCandidates.length === 1 ? rows.find(row=>row.focused && row.active) : null;
    return verified({
        tabs:rows, partial, activeTab:active?.tab ?? null,
        chromeWindowFocused:last?.incognito ? false : last?.focused ?? null,
        activeScope:"last_focused_normal_chrome_window",
        activeStatus:active ? "identified" :
            activeCandidates.length === 1 ? "excluded" :
            activeCandidates.length > 1 ? "ambiguous" : "unavailable"
    });
}
function changed(id, change) {
    const entry = tabs.get(id);
    if (entry && (change.status === "loading" || change.url)) entry.revision++;
}
function removed(id) { tabs.delete(id); }
function replaced(added, previous) { removed(previous); }

async function target(row) {
    const entry = [...tabs].find(([, t]) => t.tab === row?.tab);
    if (!entry) return null;
    const [id,state] = entry;
    const tab = await chrome.tabs.get(id).catch(()=>null);
    if (!tab || !originOf(tab) || tab.url !== state.url || state.windowId !== tab.windowId ||
        windows.get(tab.windowId) !== row.window || state.revision !== row.revision ||
        originOf(tab) !== row.origin || tab.status !== "complete") return null;
    return tab;
}

const searchPage = "https://www.google.com/search";
async function afterNavigation(id, expected, previousRevision, port, query) {
    for (let attempt=0; attempt<50 && paired===port; attempt++) {
        await delay(140);
        if (paired !== port) return unknown;
        const tab = await chrome.tabs.get(id).catch(()=>null);
        if (!tab || tab.incognito) return unknown;
        if (tab.status !== "complete" || tab.pendingUrl || tabs.get(id)?.revision === previousRevision) continue;
        if (!originOf(tab)) return {status:"redirect"};
        if (query !== undefined) {
            // Google can append its own parameters. Require the same endpoint
            // and exactly the approved query. Keep query strings out of source.
            const u = new URL(tab.url);
            const terms = u.searchParams.getAll("q");
            if (u.origin + u.pathname !== searchPage || terms.length !== 1 || terms[0] !== query || u.hash)
                return {status:"redirect"};
        } else if (tab.url !== expected) return {status:"redirect"};
        const focused = (await chrome.windows.getLastFocused({windowTypes:["normal"]})).id;
        if (paired !== port) return unknown;
        const tabState = describeTab(tab,focused);
        return query === undefined ? verified({navigated:true, source:expected, tabState}) :
            verified({navigated:true, source:searchPage, queryMatched:true, tabState});
    }
    return unknown;
}

async function download(request, port) {
    const url = request.control.href;
    const filename = new URL(url).pathname.split("/").pop();
    if (!/^[\w.-]{1,100}\.pdf$/i.test(filename) || filename.startsWith(".")) return restricted;
    const downloadId = await chrome.downloads.download({url,filename,saveAs:true,conflictAction:"uniquify"});
    let complete = false;
    try {
        for (let attempt=0; attempt<120 && paired===port; attempt++) {
            const [item] = await chrome.downloads.search({id:downloadId});
            if (!item || item.incognito || item.state === "interrupted" ||
                item.url !== url || item.finalUrl && item.finalUrl !== url ||
                item.danger !== "safe") return {status:"interrupted"};
            if (item.state === "complete") {
                complete = true;
                if (!item.exists || !/\.pdf$/i.test(item.filename) || item.mime !== "application/pdf" ||
                    !Number.isSafeInteger(item.fileSize) || item.fileSize <= 0 || item.fileSize !== item.bytesReceived ||
                    secret.test(item.filename)) return unknown;
                return verified({source:url,path:item.filename,bytes:item.fileSize});
            }
            if (attempt%2===0) port.postMessage({id:request.id,progress:item.bytesReceived});
            await delay(500);
        }
        return {status:"interrupted"};
    } finally {
        if (!complete) await chrome.downloads.cancel(downloadId).catch(()=>{});
    }
}

async function perform(request,port) {
    if (paired !== port) return restricted;
    const {action, value} = request;
    if (action === "prepare_rating") {
        if (!ready || !["Very Poor","Poor","Fair","Average","Good","Very Good","Excellent"].includes(value)) return restricted;
        rating = {port, label:value, id:crypto.randomUUID(), until:Date.now()+120000};
        return verified({prepared:true});
    }
    if (action === "list") return listing(port);
    if (action === "new_tab") {
        // Leave the user's New Tab page (including overrides) entirely private.
        if (value !== null || request.target != null || request.control != null) return restricted;
        const normal = await chrome.windows.getLastFocused({windowTypes:["normal"]});
        if (!Number.isInteger(normal?.id) || normal.id < 0 || normal.incognito || paired !== port) return restricted;
        const tab = await chrome.tabs.create({windowId:normal.id,active:true});
        if (paired !== port || !Number.isInteger(tab?.id)) return {status:"uncertain"};
        const current = await chrome.tabs.get(tab.id).catch(()=>null);
        return paired === port && current?.id === tab.id && current.windowId === normal.id &&
            !current.incognito && current.active === true ? verified({created:true,active:true}) : {status:"uncertain"};
    }
    if (action === "open" || action === "search") {
        let destination = value;
        if (action === "search") {
            if (typeof value !== "string" || !value.trim() || new TextEncoder().encode(value).length > 200 ||
                secret.test(value) || /:\/\/|[@\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/.test(value) ||
                request.target || request.control) return restricted;
            const url = new URL(searchPage);
            url.searchParams.set("q",value);
            destination = url.href;
        } else if (!originOf({url:value}) || /[?#]/.test(value)) return restricted;
        const normal = await chrome.windows.getLastFocused({windowTypes:["normal"]});
        if (!Number.isInteger(normal?.id) || normal.id < 0 || normal.incognito || paired !== port) return restricted;
        const tab = await chrome.tabs.create({windowId:normal.id,url:destination,active:true});
        return afterNavigation(tab.id,new URL(destination).href,-1,port,action === "search" ? value : undefined);
    }
    // A physical link click replaces the original document. Inspect only its
    // pinned tab and the approved destination. Never invoke a second click.
    if (action==="pointer_result" && request.control?.kind==="link") {
        const entry = [...tabs].find(([,t])=>t.tab===request.target?.tab);
        if (!entry || windows.get(entry[1].windowId)!==request.target.window) return unknown;
        const receipt = await afterNavigation(entry[0],request.control.href,request.target.revision,port);
        const row = receipt.result?.tabState;
        return row?.active && row.focused && row.tab===request.target.tab && row.window===request.target.window &&
            (await chrome.windows.get(entry[1].windowId)).focused && paired===port ? receipt : unknown;
    }
    const tab = await target(request.target);
    if (!tab) return {status:"tab_stale"};
    if ((action==="pointer_probe" || action==="pointer_result") &&
        (!tab.active || tab.pendingUrl || !(await chrome.windows.get(tab.windowId)).focused)) return stale;
    if (paired !== port) return restricted;
    if (action === "focus") {
        await chrome.tabs.update(tab.id,{active:true});
        if (paired !== port) return unknown;
        await chrome.windows.update(tab.windowId,{focused:true});
        const current = await target(request.target);
        return current?.active && (await chrome.windows.get(tab.windowId)).focused ? verified({focused:true}) : unknown;
    }
    const read = action==="read" || action==="wait";
    if (!read && !request.document) return stale;
    if (action==="reload" && /[?#]/.test(tab.url)) return restricted;
    const injection = {target:read ? {tabId:tab.id,frameIds:[0]} :
        {tabId:tab.id,documentIds:[request.document]},func:inspectPage,args:[{...request,expectedURL:tab.url}],world:"ISOLATED"};
    let result;
    for (let i=0; i<12; i++) {
        if (paired !== port) return unknown;
        let response;
        try {
            [response] = await chrome.scripting.executeScript(injection);
        } catch {
            // The old document can disappear while a navigation result is in flight.
            // Check the new tab state only. Never repeat the operation.
            if (["back","forward","reload","navigate"].includes(action) || action==="click" && request.control?.kind==="link") {
                const expected = action==="reload" ? tab.url :
                    request.control?.href || request.destination || new URL(value).href;
                return afterNavigation(tab.id,expected,request.target.revision,port);
            }
            return unknown;
        }
        if (!response || response.frameId !== 0) return unknown;
        result = response.result;
        if (read) {
            if (!await target(request.target)) return stale;
            if (result?.status==="missing") {
                await delay(220);
                continue;
            }
            if (result?.status==="verified") result.result.document=response.documentId;
            return result || unknown;
        }
        if (result?.recovery) {
            if (!await target(request.target) || paired !== port) return {status:"tab_stale"};
            result.recovery.document = response.documentId;
        }
        break;
    }
    if (read || paired!==port) return result || unknown;
    if (result?.status==="started") {
        const expected = action==="reload" ? tab.url :
            request.control?.href || request.destination || new URL(value).href;
        return afterNavigation(tab.id,expected,request.target.revision,port);
    }
    if (result?.status !== "verified" || !await target(request.target) || paired !== port)
        return result?.status==="stale" || result?.status==="restricted" ? result : unknown;
    if (action==="pointer_probe" || action==="pointer_result") {
        const current = await target(request.target);
        return current?.active && !current.pendingUrl && (await chrome.windows.get(current.windowId)).focused &&
            paired===port ? result : unknown;
    }
    if (action==="close" && result.result.ready) {
        await chrome.tabs.remove(tab.id);
        return (await chrome.tabs.query({windowType:"normal"})).some(t=>t.id===tab.id) ? unknown : verified({closed:true});
    }
    if (action==="download" && result.result.ready) return download(request,port);
    return result;
}

function disconnect(port) {
    if (!port || paired !== port) return;
    paired = null;
    rating = null;
    ready = false;
    tabs.clear();
    windows.clear();
    chrome.tabs.onUpdated.removeListener(changed);
    chrome.tabs.onRemoved.removeListener(removed);
    chrome.tabs.onReplaced.removeListener(replaced);
    chrome.action.setBadgeText({text:""});
    port.disconnect();
}
chrome.runtime.onMessage.addListener((message,sender,respond)=>{
    if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("pair.html")) return;
    if (message.stop) disconnect(paired);
    if (!message.pair || paired || !/^[0-9a-f]{32}$/.test(message.pair)) {
        respond(ready ? "Paired. Approve operations in J.A.R.V.I.S." :
            paired ? "Pairing is in progress." : "Disconnected. Enter the code from Settings or your assistant console.");
        return;
    }
    const port = chrome.runtime.connectNative("org.jarvis.paired");
    paired = port;
    port.onDisconnect.addListener(()=>{
        void chrome.runtime.lastError;
        if (paired !== port) return;
        const wasReady = ready;
        disconnect(port);
        if (!wasReady) respond("Pairing failed. Check the code and native host registration.");
    });
    port.onMessage.addListener(async request=>{
        if (paired !== port) return;
        if (request.pairError && !ready) {
            respond(request.pairError);
            disconnect(port);
            return;
        }
        if (request.paired && !ready) {
            ready = true;
            chrome.tabs.onUpdated.addListener(changed);
            chrome.tabs.onRemoved.addListener(removed);
            chrome.tabs.onReplaced.addListener(replaced);
            chrome.action.setBadgeText({text:"ON"});
            respond("Paired. Approve operations in J.A.R.V.I.S.");
            return;
        }
        if (!ready || !request.id) return;
        let reply;
        try { reply = await perform(request,port); }
        catch { reply = unknown; }
        if (paired === port) port.postMessage({id:request.id,...reply});
    });
    port.postMessage({pair:message.pair});
    return true;
});
