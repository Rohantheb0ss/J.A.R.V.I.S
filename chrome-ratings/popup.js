const bridge = "gpioompgcdpmkcomlfemglmlcggpcacg";
const statusLine = document.querySelector("[role=status]");
const apply = document.querySelector("#apply");
const section = document.querySelector("section");
const show = text => { statusLine.textContent = text; };
document.querySelector("#cancel").onclick = () => window.close();

async function activeForm() {
    const [tab] = await chrome.tabs.query({active:true,currentWindow:true});
    if (!tab?.incognito || tab.status !== "complete" || tab.pendingUrl || !tab.url?.startsWith("https://")) return null;
    const url = new URL(tab.url);
    if (url.username || url.password || url.port) return null;
    return tab;
}

async function review() {
    const tab = await activeForm();
    if (!tab) return show("Open this button on the loaded HTTPS form in Incognito. Allow only J.A.R.V.I.S. Ratings in Incognito first.");
    const proposal = await chrome.runtime.sendMessage(bridge,{action:"review"});
    if (!proposal) return show("Pair Chrome in J.A.R.V.I.S. and ask it to prepare your rating. Open this popup within two minutes.");
    const {id,label} = proposal;
    const run = target => chrome.scripting.executeScript({
        target:{tabId:tab.id,...target}, func:rateForm, args:[label,id,!!target.documentIds]
    });
    const [{documentId,result}] = await run({frameIds:[0]});
    if (result?.error) return show(result.error);
    if (!documentId || !result?.titles?.length) return show("No eligible unanswered “" + label + "” ratings found. Check other questions manually.");
    document.querySelector("h1").textContent = "Select “" + label + "”?";
    show(new URL(tab.url).origin + " · " + result.titles.length + " matched · " + result.skipped + " groups skipped");
    for (const title of result.titles) {
        const row = document.createElement("li");
        row.textContent = title;
        document.querySelector("ol").append(row);
    }
    section.hidden = apply.hidden = false;
    apply.textContent = "Select “" + label + "” × " + result.titles.length;
    apply.onclick = async () => {
        apply.disabled = true;
        try {
            const current = await activeForm();
            if (current?.id !== tab.id || current.windowId !== tab.windowId || current.url !== tab.url)
                return show("Tab changed. Reopen on the intended form.");
            const permit = await chrome.runtime.sendMessage(bridge,{action:"consume",id});
            if (permit?.label !== label) return show("Request expired, changed or disconnected. Ask again.");
            const [response] = await run({documentIds:[documentId]});
            if (response?.result?.count !== result.titles.length) return show(response?.result?.error || "Could not verify all answers. Check the form.");
            document.querySelector("h1").textContent = "Selections verified";
            show("Selected “" + label + "” on " + result.titles.length + " questions. Check the page and submit it yourself if ready.");
        } catch {
            show("Unable to verify completion. Check the form for partial changes before retrying.");
        } finally {
            apply.hidden = section.hidden = true;
        }
    };
}
review().catch(()=>show("Could not preview. Reload the paired Chrome extension, reconnect J.A.R.V.I.S. and use a supported form."));
