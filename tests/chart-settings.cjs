// Optional Windows integration check after npm --prefix desktop run build.
// Run with node --test tests/chart-settings.cjs and Playwright available to Node.
// Only local Vite assets, simulated assistant events and browser-private files.
const assert = require("node:assert/strict");
const test = require("node:test");
const { existsSync } = require("node:fs");
const path = require("node:path");

test("Settings and Tools scroll independently and filtered chart exports keep their scope", async t => {
  const { chromium } = require("playwright");
  const browser = await chromium.launch({channel: "msedge", headless: true});
  t.after(() => browser.close());
  const page = await browser.newPage({viewport: {width: 1140, height: 770}, reducedMotion: "no-preference"});
  page.setDefaultTimeout(8000);
  const dist = path.resolve(__dirname, "../desktop/dist");
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    const asset = path.resolve(dist, "." + (url.pathname === "/" ? "/index.html" : url.pathname));
    if (url.origin !== "http://localhost:48221" || !asset.startsWith(dist + path.sep) || !existsSync(asset))
      return route.abort();
    return route.fulfill({path: asset});
  });
  await page.addInitScript(() => {
    const listeners = new Map();
    window.emitFixture = payload => listeners.get("assistant")({event: "assistant", payload});
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener() {}};
    window.__TAURI_INTERNALS__ = {
      metadata: {currentWindow: {label:"main"}, currentWebview: {label:"main"}},
      transformCallback: fn => fn,
      invoke: async (name, args) => {
        if (name === "plugin:event|listen") {
          listeners.set(args.event, args.handler);
          return listeners.size;
        }
        if (name === "dispatch") throw Error("Unexpected provider dispatch");
        return null;
      },
    };
    // Exercise a real writer and close. Never display an OS dialog in automation.
    window.showSaveFilePicker = async ({suggestedName}) => {
      const dir = await navigator.storage.getDirectory();
      window.saved = await dir.getFileHandle(suggestedName, {create:true});
      return window.saved;
    };
  });
  await page.goto("http://localhost:48221/");
  const button = name => page.getByRole("button", {name, exact:true});
  await button("Settings").click();
  await page.evaluate(() => window.emitFixture({kind:"ready", model:"Fixture", effort:"medium",
    calendar:{reads:false, message:"Disconnected"}}));
  await page.evaluate(() => document.fonts.ready);
  const link = id => page.locator('.section-index [data-section="' + id + '"]');
  const fixed = () => page.evaluate(() => ["header", ".section-index", ".command"].map(selector => {
    const {x,y,width,height} = document.querySelector(selector).getBoundingClientRect();
    return [x,y,width,height];
  }));
  for (const [name, last, first] of [
    ["Settings", "providers", "shortcuts"],
    ["Tools", "automation", "public-web"],
  ]) {
    if (name === "Tools") {
      await button("Tools").click();
      await page.evaluate(() => window.emitFixture({kind:"toolbox",data:{
        profiles:[], grants:[], checkpoint:null, memory:false, notifications:false, automation:null,
      }}));
      await link(last).waitFor();
    }
    for (const viewport of [{width:1140,height:770}, {width:780,height:620}]) {
      await page.setViewportSize(viewport);
      const initial = await fixed();
      const targets = name === "Tools"
        ? [last, first, "permissions", "notebook", "checkpoint", "profiles", first]
        : [last, first];
      for (const id of targets) {
        await link(id).click();
        assert.equal(await link(id).getAttribute("aria-current"), "location");
        await page.waitForFunction(id => {
          const pane = document.querySelector(".desktop-settings, .tools-pane");
          const section = document.getElementById(id);
          const heading = section.querySelector("h3") ?? section;
          const inset = parseFloat(getComputedStyle(pane).scrollPaddingTop);
          const offset = heading.getBoundingClientRect().top - pane.getBoundingClientRect().top - inset;
          return Math.abs(offset) < 1 ||
            (offset > 0 && Math.abs(pane.scrollHeight - pane.clientHeight - pane.scrollTop) < 1);
        }, id);
        // Check the highlight after the last native scroll event has painted.
        await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
        assert.deepEqual(await fixed(), initial);
        assert.equal(await link(id).getAttribute("aria-current"), "location");
      }
    }
  }
  await button("Tasks").click();
  const data = {type:"bar", title:"Output", x:"Day", labels:["Mon","Tue","Wed","Thu"],
    series:[{name:"A",unit:"kW",values:[1,null,-2,3]},{name:"B",values:[10,11,12,13]}]};
  await page.evaluate(text => window.emitFixture({kind:"answer",text,usage:""}),
    "```chart\n" + JSON.stringify(data) + "\n```");
  await page.getByLabel("Chart type").selectOption("line");
  await button("B").click();
  await button("Zoom in").click();
  const width = await page.locator(".data-chart canvas").evaluate(c => c.width);
  await button("Export").click();
  await page.getByRole("button", {name:/Save chart as PNG/}).click();
  await page.getByText("PNG saved.", {exact:true}).waitFor();
  const image = await page.evaluate(async () => {
    const bitmap = await createImageBitmap(await window.saved.getFile());
    const ctx = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d");
    ctx.drawImage(bitmap,0,0);
    bitmap.close();
    const {width,height} = ctx.canvas;
    const pixels = ctx.getImageData(0,0,width,height).data;
    return {width, opaque:pixels.every((byte,i) => i%4 !== 3 || byte === 255)};
  });
  assert.deepEqual(image,{width:2*width,opaque:true});
  await button("Export").click();
  await page.getByRole("button", {name:/Save data as CSV/}).click();
  await page.getByText("CSV saved.", {exact:true}).waitFor();
  assert.equal(await page.evaluate(async () => (await window.saved.getFile()).text()),
    '"Day","A (kW)","B"\r\n"Mon",1,10\r\n"Tue",,11\r\n"Wed",-2,12\r\n"Thu",3,13\r\n');
  assert.equal(await button("B").getAttribute("aria-pressed"), "false");
  assert.equal(await button("Zoom out").isEnabled(), true);
});
