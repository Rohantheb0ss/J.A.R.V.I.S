// Run with node --test tests/chrome-session.cjs. Only simulated Chrome APIs.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const {createHash} = require("node:crypto");
const folder = path.resolve(__dirname,"../chrome-extension");
const load = file => fs.readFileSync(path.join(folder,file),"utf8");

function fixture() {
    const rows = [
        {id:1, windowId:10, status:"complete", url:"https://example.org/a", title:"First", active:true},
        {id:2, windowId:20, status:"complete", url:"https://example.org/b?q=private", title:"Second", active:false},
        {id:3, windowId:30, status:"complete", url:"https://example.org/", title:"Private", incognito:true},
        {id:4, windowId:40, status:"complete", url:"https://example.org/?token=private", title:"Protected"},
        {id:5, windowId:10, status:"complete", url:"chrome://settings", title:"Settings"}
    ];
    const calls = [];
    const port = {postMessage:m=>calls.push(m)};
    const chrome = {
        runtime:{onMessage:{addListener(){}},onMessageExternal:{addListener(fn){chrome.review=fn;}}},
        windows:{
            getLastFocused:async()=>({id:10}),
            update:async id=>calls.push(["focus",id]),
            get:async()=>({focused:true})
        },
        tabs:{
            query:async()=>rows,
            get:async id=>rows.find(t=>t.id===id),
            update:async(id,patch)=>Object.assign(rows.find(t=>t.id===id),patch),
            remove:async id=>rows.splice(rows.findIndex(t=>t.id===id),1),
            create:async options=>{
                calls.push(options);
                const tab={...options,status:"complete",id:6,title:"Opened"};
                rows.push(tab);
                return tab;
            }
        },
        scripting:{executeScript:async options=>{
            calls.push(options.target);
            return [{frameId:0,result:{status:"verified",result:{ready:true}}}];
        }},
        downloads:{}
    };
    const context=vm.createContext({URL,TextEncoder,chrome,crypto:require("node:crypto"),importScripts(){},inspectPage(){},port,
        setTimeout:fn=>queueMicrotask(fn)});
    vm.runInContext(load("worker.js") + "\npaired = port;",context);
    return {context,rows,chrome,calls,port};
}
test("manifest key binds the popup, Windows registration and native host",()=>{
    const manifest=JSON.parse(load("manifest.json"));
    const hash=createHash("sha256").update(Buffer.from(manifest.key,"base64")).digest("hex");
    const id=Array.from(hash.slice(0,32),c=>String.fromCharCode(97+parseInt(c,16))).join("");
    assert.ok(load("register.ps1").includes("chrome-extension://"+id+"/"));
    assert.ok(load("../src/agent/browser/live/pipe.rs").includes("chrome-extension://"+id+"/"));
    assert.equal(manifest.incognito,"not_allowed");
    assert.equal(manifest.content_scripts,undefined);
    assert.equal(manifest.permissions.includes("debugger"),false);
});
test("scoped tab discovery, switching, closed tabs, redirects and stale generations",async()=>{
    const {context,rows,port,calls}=fixture();
    const listing=await context.perform({action:"list"},port);
    const [a,b]=listing.result.tabs;
    assert.equal(listing.result.tabs.length,2);
    assert.equal(a.focused,true);
    assert.equal(listing.result.activeTab,a.tab);
    assert.equal(listing.result.activeStatus,"identified");
    assert.ok(!JSON.stringify(listing).includes("private"));
    assert.equal((await context.perform({action:"focus",target:b},port)).status,"verified");
    assert.deepEqual(calls[0],["focus",20]);
    context.changed(1,{status:"loading"});
    assert.equal((await context.perform({action:"close",target:a,document:"doc"},port)).status,"tab_stale");
    assert.equal(rows.length,5);
    assert.equal((await context.perform({action:"close",target:b,document:"doc"},port)).status,"verified");
    assert.equal((await context.perform({action:"focus",target:b},port)).status,"tab_stale");
    assert.equal((await context.perform({action:"open",value:"https://example.org/new"},port)).status,"verified");
    assert.equal((await context.afterNavigation(6,"https://example.org/other",-1,port)).status,"redirect");
    assert.equal((await context.perform({action:"open",value:"file:///secret"},port)).status,"restricted");
    assert.equal((await context.perform({action:"list"},{})).status,"restricted");
});
test("ratings handoff is popup-only, one-use, expires and never touches a tab",async()=>{
    const {context,chrome,port,calls}=fixture();
    const manifest=JSON.parse(load("../chrome-ratings/manifest.json"));
    const hash=createHash("sha256").update(Buffer.from(manifest.key,"base64")).digest("hex");
    const id=Array.from(hash.slice(0,32),c=>String.fromCharCode(97+parseInt(c,16))).join("");
    assert.deepEqual(manifest.permissions,["activeTab","scripting"]);
    for (const key of ["host_permissions","content_scripts","background"]) assert.equal(manifest[key],undefined);
    const popup={id,url:"chrome-extension://"+id+"/ratings.html"};
    function get(action="review",ticket,sender=popup) {
        let reply;
        chrome.review({action,id:ticket},sender,r=>{reply=r});
        return reply;
    }
    const stage=(value="Good")=>context.perform({action:"prepare_rating",value},port);
    assert.equal((await stage()).status,"restricted");
    vm.runInContext("ready=true",context);
    assert.equal((await stage("Submit")).status,"restricted");
    assert.equal((await stage()).result.prepared,true);
    assert.equal(get("review",null,{...popup,id:"other"}),undefined);
    assert.equal(get("review",null,{...popup,url:"https://example.org/"}),undefined);
    const first=get();
    assert.equal(first.label,"Good");
    await stage("Fair");
    assert.equal(get("consume",first.id),null);
    assert.equal(get("consume",get().id).label,"Fair");
    assert.equal(get(),null);
    await stage();
    vm.runInContext("rating.until=0",context);
    assert.equal(get(),null);
    await stage();
    vm.runInContext("paired=null",context);
    assert.equal(get(),null);
    assert.deepEqual(calls,[]);
});
test("new_tab verifies a normal active tab without reading its URL, title or page", async()=>{
    const {context,port,chrome,calls}=fixture();
    const request={action:"new_tab",value:null};
    for (const extra of [{value:"https://example.org/"},{target:{}},{control:{}}]) {
        assert.equal((await context.perform({...request,...extra},port)).status,"restricted");
    }
    assert.equal(calls.length,0);
    const reply=await context.perform(request,port);
    assert.equal(reply.status,"verified");
    assert.deepEqual(JSON.parse(JSON.stringify(reply.result)),{created:true,active:true});
    assert.deepEqual(JSON.parse(JSON.stringify(calls)),[{windowId:10,active:true}]);
    chrome.tabs.get=async id=>({id,windowId:10,active:false});
    assert.equal((await context.perform(request,port)).status,"uncertain");
    chrome.windows.getLastFocused=async()=>({id:10,incognito:true});
    assert.equal((await context.perform(request,port)).status,"restricted");
    assert.equal(calls.length,2);
});

test("Aether is private but search and open can start without a usable active tab", async()=>{
    const {context,rows,chrome,calls,port}=fixture();
    rows[0].url="chrome-extension://example/newtab.html";
    rows[0].title="Aether · New Tab";
    chrome.windows.getLastFocused=async()=>({id:10,focused:false});
    const listing=await context.perform({action:"list"},port);
    assert.equal(listing.result.activeStatus,"excluded");
    assert.equal(listing.result.activeTab,null);
    assert.doesNotMatch(JSON.stringify(listing),/Aether|chrome-extension:/);
    const query="recent tech news & laptops";
    const result=await context.perform({action:"search",value:query},port);
    assert.equal(result.status,"verified");
    assert.equal(result.result.source,"https://www.google.com/search");
    assert.equal(result.result.queryMatched,true);
    assert.equal(result.result.tabState.tab.startsWith("t"),true);
    assert.equal(calls.length,1);
    const url=new URL(calls[0].url);
    assert.equal(url.origin,"https://www.google.com");
    assert.deepEqual([...url.searchParams],[["q",query]]);
    assert.equal(calls[0].windowId,10);
    assert.equal(rows[0].url,"chrome-extension://example/newtab.html");
    const other=fixture();
    other.rows[0].url="chrome://newtab/";
    assert.equal((await other.context.perform({action:"open",value:"https://example.org/"},other.port)).status,"verified");
    assert.equal(other.calls.length,1);
});

test("search is a bounded new-tab action and never verifies a different query or private window", async()=>{
    const {context,rows,chrome,calls,port}=fixture();
    for(const value of ["","  ","x".repeat(201),"password 123456","https://example.org/path","a\nb"])
        assert.equal((await context.perform({action:"search",value},port)).status,"restricted");
    assert.equal((await context.perform({action:"open",value:"https://example.org/?q=test"},port)).status,"restricted");
    chrome.windows.getLastFocused=async()=>({id:10,incognito:true});
    assert.equal((await context.perform({action:"search",value:"news"},port)).status,"restricted");
    assert.equal(calls.length,0);
    chrome.windows.getLastFocused=async()=>({id:10});
    chrome.tabs.get=async id=>({...rows.find(t=>t.id===id),url:"https://www.google.com/search?q=other"});
    assert.equal((await context.perform({action:"search",value:"news"},port)).status,"redirect");
    assert.equal(calls.length,1);
});
test("an excluded active tab reveals neither its title nor its URL",async()=>{
    const {context,rows,port}=fixture();
    rows[0].active=false;
    rows[1].active=true;
    rows[4].active=true;
    const listing=await context.perform({action:"list"},port);
    assert.equal(listing.result.activeTab,null);
    assert.equal(listing.result.activeStatus,"excluded");
    assert.equal(listing.result.tabs.find(row=>!row.focused).active,true);
    assert.doesNotMatch(JSON.stringify(listing),/Settings|chrome:\/\/settings/);
});
test("terminal focus does not remove Chrome's last active tab or guess an ambiguous one",async()=>{
    const {chrome,context,rows,port}=fixture();
    chrome.windows.getLastFocused=async()=>({id:10,focused:false});
    const first=(await context.perform({action:"list"},port)).result;
    assert.equal(first.chromeWindowFocused,false);
    assert.equal(first.activeTab,first.tabs.find(row=>row.focused && row.active).tab);
    rows[4].active=true;
    const ambiguous=(await context.perform({action:"list"},port)).result;
    assert.equal(ambiguous.activeTab,null);
    assert.equal(ambiguous.activeStatus,"ambiguous");
});
test("dynamic waits use only the top frame and actions bind the document without replay on unload",async()=>{
    const {chrome,context,port,rows}=fixture();
    const [target]=(await context.perform({action:"list"},port)).result.tabs;
    const document="owned-page";
    let count=0;
    chrome.scripting.executeScript=async ({target:scope,world,args})=>{
        count++;
        assert.equal(scope.tabId,1);
        assert.equal(world,"ISOLATED");
        assert.equal(args[0].expectedURL,rows[0].url);
        if (count<3) {
            assert.equal(scope.frameIds[0],0);
            return [{frameId:0,documentId:document,result:count===1 ? {status:"missing"} : {status:"verified",result:{}}}];
        }
        assert.equal(scope.documentIds[0],document);
        rows[0].url="https://example.org/detail";
        context.changed(1,{status:"loading"});
        throw new Error("Old document unloaded");
    };
    const read=await context.perform({action:"wait",target,value:"details"},port);
    assert.equal(read.result.document,document);
    const next=await context.perform({action:"click",target,document,control:{kind:"link",href:"https://example.org/detail"}},port);
    assert.equal(next.status,"verified");
    assert.equal(next.result.tabState.tab,target.tab);
    assert.equal(count,3);
    assert.equal((await context.perform({action:"close",target,document},port)).status,"tab_stale");
});
test("stale-link refresh stays in the approved document and never repeats dispatch",async()=>{
    const {chrome,context,port}=fixture();
    const [target]=(await context.perform({action:"list"},port)).result.tabs;
    const recovery={source:"https://example.org/a",revision:8,elements:[{ref:"fresh",kind:"link",href:"https://example.org/detail"}]};
    let calls=0;
    chrome.scripting.executeScript=async ({target:scope})=>{
        calls++;
        assert.equal(scope.documentIds[0],"original");
        return [{frameId:0,documentId:"original",result:{status:"stale",recovery}}];
    };
    const result=await context.perform({action:"click",target,document:"original",control:{kind:"link",href:"https://example.org/detail"}},port);
    assert.equal(result.status,"stale");
    assert.equal(result.recovery.document,"original");
    assert.equal(result.recovery.elements[0].ref,"fresh");
    assert.equal(calls,1);
});
test("PDF requires Save As, matching source, completion, actual path and size",async()=>{
    const {chrome,context,port}=fixture();
    const url="https://example.org/report.pdf";
    const request={control:{href:url}};
    const row={id:9,url,finalUrl:url,filename:"C:\\Owned\\report.pdf",state:"complete",
        exists:true,danger:"safe",mime:"application/pdf",fileSize:50,bytesReceived:50};
    let cancelled=0;
    chrome.downloads={
        download:async args=>{assert.equal(args.saveAs,true);assert.equal(args.filename,"report.pdf");return 9;},
        search:async query=>{assert.equal(query.id,9);return [row];},
        cancel:async()=>cancelled++
    };
    const receipt=await context.download(request,port);
    assert.equal(receipt.status,"verified");
    assert.equal(receipt.result.bytes,50);
    assert.equal(receipt.result.path,row.filename);
    row.bytesReceived=10;
    assert.equal((await context.download(request,port)).status,"unknown");
    row.state="interrupted";
    assert.equal((await context.download(request,port)).status,"interrupted");
    row.state="in_progress";
    row.danger="dangerous";
    assert.equal((await context.download(request,port)).status,"interrupted");
    assert.equal(cancelled,2);
    assert.equal((await context.download({control:{href:"https://example.org/x.exe"}},port)).status,"restricted");
});

test("a disconnected Chrome session cannot publish a pending navigation into a new pairing", async()=>{
    const {context,chrome,port,calls}=fixture();
    chrome.windows.getLastFocused=async()=>{
        // The fixture swaps the paired port after the tab is opened but before readback.
        if (calls.length) vm.runInContext("paired = {}",context);
        return {id:10};
    };
    const reply=await context.perform({action:"open",value:"https://example.org/new"},port);
    assert.equal(calls.length,1);
    assert.equal(reply.status,"unknown");
    assert.equal(vm.runInContext("tabs.size",context),0);
});

test("a tab listing that finishes after disconnect leaves the next pairing empty", async()=>{
    const {context,chrome,port,rows}=fixture();
    chrome.tabs.query=async()=>{
        vm.runInContext("paired = {}",context);
        return rows;
    };
    const reply=await context.perform({action:"list"},port);
    assert.equal(reply.status,"unknown");
    assert.equal(vm.runInContext("tabs.size",context),0);
});

test("physical Chrome probes read only the focused pinned document; links need exact readback",async()=>{
    const {context,rows,chrome,port,calls}=fixture();
    const [target]=(await context.perform({action:"list"},port)).result.tabs;
    const probe={target,document:"doc1",action:"pointer_probe"};
    assert.equal((await context.perform(probe,port)).status,"verified");
    assert.equal(calls.length,1);
    assert.deepEqual(Array.from(calls[0].documentIds),["doc1"]);
    rows[0].active=false;
    assert.equal((await context.perform(probe,port)).status,"stale");
    rows[0].active=true;
    chrome.windows.get=async()=>({focused:false});
    assert.equal((await context.perform(probe,port)).status,"stale");
    chrome.windows.get=async()=>({focused:true});
    const receipt={...probe,action:"pointer_result",control:{kind:"link",href:"https://example.org/destination"}};
    rows[0].url="https://example.org/unexpected";
    context.changed(1,{url:rows[0].url});
    assert.notEqual((await context.perform(receipt,port)).status,"verified");
    rows[0].url=receipt.control.href;
    assert.equal((await context.perform(receipt,port)).result.navigated,true);
    assert.equal(calls.length,1);
    assert.equal((await context.perform(probe,port)).status,"tab_stale");
});

test("physical click checks visibility, zoom, occlusion, revision and a real state change without DOM input",()=>{
    const control={kind:"checkbox",ref:"r",checked:false,disabled:false,label:"Details"};
    const el={type:"checkbox",checked:false,isConnected:true,click(){assert.fail("extension click");},
        getClientRects:()=>[1],checkVisibility:()=>true,getAttribute:k=>k==="aria-label"?"Details":null,
        matches:s=>s==="input[type=checkbox],input[type=radio]",closest:s=>s.startsWith("a[href]")?el:null,
        getBoundingClientRect:()=>({left:20,right:40,top:50,bottom:70})};
    const state={revision:7,nodes:new Map([["r",el]])};
    const scope=vm.createContext({__jarvisPairedPage:state,URL,location:new URL("https://example.org/"),
        document:{querySelector:()=>null,elementFromPoint:()=>el},visualViewport:{scale:1},
        innerWidth:400,innerHeight:300,devicePixelRatio:1.25});
    vm.runInContext(load("page.js")+"\nself=top=globalThis;",scope);
    const ask=(action="pointer_probe",value="true")=>scope.inspectPage({action,control,revision:7,value});
    assert.equal(ask("pointer_probe","false").status,"restricted");
    scope.visualViewport.scale=2;
    assert.equal(ask().status,"restricted");
    scope.visualViewport.scale=1;
    scope.document.elementFromPoint=()=>null;
    assert.equal(ask().status,"stale");
    scope.document.elementFromPoint=()=>el;
    assert.deepEqual(Array.from(ask().result.viewport),[38,75,500,375]);
    assert.equal(ask("pointer_result").status,"unknown");
    assert.equal(ask().status,"verified");
    assert.equal(el.checked,false);
    state.nodes.clear();
    state.revision++;
    assert.equal(ask().status,"stale");
    el.checked=true;
    assert.equal(ask("pointer_result").result.matched,true);
    assert.equal(ask("pointer_result").status,"stale");
});
