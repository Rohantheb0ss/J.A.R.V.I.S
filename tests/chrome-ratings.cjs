const test = require("node:test");
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {JSDOM} = require("../desktop/node_modules/jsdom");
const form = readFileSync(__dirname+"/../chrome-ratings/form.js","utf8");
const html = `<form>
<fieldset><legend>Clarity</legend>
<label><input type="radio" name="one">Very Good</label>
<label><input type="radio" name="one">Good</label>
<label><input type="radio" name="one">Poor</label></fieldset>
<div role="radiogroup" aria-label="Pacing">
<div role="radio" aria-checked="false" aria-label="Good"></div>
<div role="radio" aria-checked="false" aria-label="Fair"></div></div>
<label for="four">Examples</label>
<select id="four"><option value="">Choose</option><option>Excellent</option><option>Good</option></select>
<table><tr><th>Criteria</th><th>Good</th><th>Excellent</th></tr>
<tr><th scope="row">Support</th><td><input type="radio" name="two"></td><td><input type="radio" name="two"></td></tr></table>
<button type="submit">Submit</button></form>`;

function fixture(t,markup=html) {
    const {window:w} = new JSDOM(markup,{url:"https://survey.example.org/",runScripts:"outside-only",pretendToBeVisual:true});
    t.after(()=>w.close());
    Object.defineProperty(w.HTMLElement.prototype,"innerText",{get(){return this.textContent;}});
    w.HTMLElement.prototype.getClientRects = ()=>[{}];
    w.HTMLElement.prototype.checkVisibility = ()=>true;
    const doc = w.document;
    let submitted = false;
    doc.addEventListener("submit",e=>{e.preventDefault();submitted=true;});
    const rate=w.eval("("+form+")");
    return {w,doc,submitted:()=>submitted,review:()=>rate("Good","a",false),apply:()=>rate("Good","a",true)};
}

test("preview does not modify anything, confirmation fills exact visible ratings once, never submits",async t=>{
    const {doc,review,apply,submitted}=fixture(t);
    doc.querySelector("[role=radio]").onclick=e=>e.target.setAttribute("aria-checked","true");
    assert.deepEqual(Array.from((await review()).titles),["Clarity","Pacing","Examples","Support"]);
    assert.equal(doc.querySelector("input:checked"),null);
    assert.equal(doc.querySelector("select").value,"");
    assert.equal((await apply()).count,4);
    assert.equal(doc.querySelectorAll("input")[0].checked,false);
    assert.equal(doc.querySelectorAll("input")[1].checked,true);
    assert.equal(doc.querySelector("select").value,"Good");
    assert.ok((await apply()).error);
    assert.equal(submitted(),false);
});

test("skips existing answers, disabled, hidden, ambiguous and unrelated fields",async t=>{
    const {doc,review}=fixture(t,html+'<fieldset><legend>Consent</legend><label><input type="radio" name="other">Good</label><label><input type="radio" name="other">Excellent</label></fieldset>');
    doc.querySelector("input").checked=true;
    doc.querySelector("[role=radio]").hidden=true;
    doc.querySelector("select").disabled=true;
    doc.querySelector("table tr").lastChild.textContent="Good";
    assert.equal((await review()).titles.length,0);
    assert.equal(doc.querySelector("input").checked,true);
});

test("requires identical document, unanswered controls, preview and age",async t=>{
    for (const change of [
        (d)=>d.querySelector("legend").textContent="Different",
        (d)=>d.querySelector("input").replaceWith(d.querySelector("input").cloneNode(true)),
        (d)=>d.querySelector("input").checked=true,
        (d,w)=>w.history.pushState(null,"","/new"),
        (d,w)=>w.jarvisRatingPreview.until=0,
        (d)=>d.body.insertAdjacentHTML("beforeend",'<input type="password">')
    ]) {
        const {doc,w,review,apply}=fixture(t);
        await review();
        change(doc,w);
        assert.ok((await apply()).error);
        assert.equal(doc.querySelectorAll("input")[1].checked,false);
    }
});

test("unverified custom control stops later selections and cannot be replayed",async t=>{
    const {doc,review,apply,submitted}=fixture(t);
    await review();
    assert.match((await apply()).error,/partial/);
    assert.equal(doc.querySelector("select").value,"");
    assert.ok((await apply()).error);
    assert.equal(submitted(),false);
});

test("popup requires the chosen private tab and a single fresh approval before applying",async t=>{
    for (const state of ["normal","changed","expired","ok"]) {
        const {w,doc}=fixture(t,readFileSync(__dirname+"/../chrome-ratings/ratings.html","utf8"));
        const tab={incognito:state!=="normal",status:"complete",id:7,windowId:3,url:"https://survey.example.org/form"};
        const actions=[];
        w.chrome={
            tabs:{query:async()=>[{...tab}]},
            runtime:{sendMessage:async(_extension,message)=>{
                actions.push(message.action);
                if (state==="expired" && message.action==="consume") return null;
                return {id:"once",label:"Good"};
            }},
            scripting:{executeScript:async({target,args})=>{
                assert.equal(target.tabId,7);
                if (args[2]) {
                    actions.push("apply");
                    assert.equal(target.documentIds[0],"doc-1");
                    return [{result:{count:1}}];
                }
                assert.equal(target.frameIds[0],0);
                return [{documentId:"doc-1",result:{titles:["<img>"],skipped:0}}];
            }}
        };
        w.eval(form+"\n"+readFileSync(__dirname+"/../chrome-ratings/popup.js","utf8"));
        await new Promise(resolve=>setImmediate(resolve));
        if (state==="normal") {
            assert.deepEqual(actions,[]);
            continue;
        }
        assert.deepEqual(actions,["review"]);
        assert.equal(doc.querySelector("li").textContent,"<img>");
        assert.equal(doc.querySelector("img"),null);
        if (state==="changed") tab.id=9;
        await doc.querySelector("#apply").onclick();
        assert.deepEqual(actions,state==="ok"?["review","consume","apply"]:state==="changed"?["review"]:["review","consume"]);
    }
});
