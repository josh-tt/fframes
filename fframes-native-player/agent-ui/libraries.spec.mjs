import { test, expect } from "@playwright/test";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
test("large result sets request visible rows and retain source identity after scrolling", async ({
  page,
}) => {
  await page.setViewportSize({ width: 310, height: 620 });
  await page.addInitScript(() => {
    const s = {
      query: "",
      ack: 0,
      location: null,
      selected: null,
      pending: false,
      error: null,
      scroll: 0,
      grid: false,
      cols: 1,
      total: 38806,
      track: "Track A1",
      crumbs: ["Libraries"],
    };
    window.requests = [];
    window.mock = s;
    let first = 0,
      last = 32;
    window.ipc = {
      postMessage(raw) {
        let m = JSON.parse(raw);
        window.requests.push(m);
        if (m.op === "range") {
          first = m.first;
          last = m.last;
        } else if (m.op === "scroll") s.scroll = m.y;
        else if (m.op !== "ready") return;
        queueMicrotask(() =>
          window.libraryUpdate({
            ...s,
            first,
            rows:
              s.rows ??
              Array.from({ length: last - first }, (_, n) => ({
                name: "Kick " + (first + n),
                source: { library: "logic", path: first + n + ".caf" },
                metadata_summary: "",
                membership: null,
              })),
          })
        );
      },
    };
  });
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await expect(page.locator(".entry").first()).toBeVisible();
  await page.locator(".scroll").evaluate(e => {
    e.scrollTop = 42000;
  });
  await expect(
    page.locator(".entry").filter({ hasText: "Kick 1000" })
  ).toBeVisible();
  expect(await page.locator(".entry").count()).toBeLessThan(30);
  await page.getByRole("button", { name: "Kick 1000", exact: true }).click();
  expect(
    await page.evaluate(
      () => window.requests.findLast(m => m.op === "listen")?.source.path
    )
  ).toBe("1000.caf");
  await page.keyboard.press("ArrowDown");
  await expect(page.locator(".main:focus")).toHaveText("Kick 1001");
  await page.keyboard.press("End");
  await expect(page.locator(".main:focus")).toHaveText("Kick 38805");
  await page.keyboard.press("Home");
  await expect(page.locator(".main:focus")).toHaveText("Kick 0");
  await page.getByRole("textbox").focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  expect(await page.evaluate(() => window.requests.at(-1))).toMatchObject({
    op: "listen",
    i: 1,
  });
  await page.evaluate(() =>
    window.libraryUpdate(
      Object.assign(window.mock, {
        query: "",
        ack: 0,
        cols: 1,
        grid: false,
        scroll: 0,
        first: 0,
        total: 1,
        location: { library: "logic", path: "Loops/Kicks" },
        rows: [
          {
            name: "One shots",
            membership: "none",
            source: { library: "logic", path: "Loops/Kicks/One shots" },
          },
        ],
        crumbs: ["Libraries", "Logic", "Loops", "Kicks"],
        track: "Track A1",
      })
    )
  );
  const path = page.getByRole("navigation", { name: "Library path" });
  await expect(path.locator("[aria-current=page]")).toHaveText("Kicks");
  await path.getByRole("button", { name: "Parent folders" }).click();
  await page.getByRole("menuitem", { name: "Loops" }).click();
  expect(await page.evaluate(() => window.requests.at(-1))).toMatchObject({
    op: "crumb",
    i: 2,
  });
  await page.getByRole("textbox").focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  expect(await page.evaluate(() => window.requests.at(-1))).toMatchObject({
    op: "folder",
    i: 0,
  });
});

test("media tabs, asset usage and editor controls dispatch the displayed actions", async ({page})=>{
 await page.addInitScript(()=>{window.requests=[];window.ipc={postMessage:m=>window.requests.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve("libraries.html")).href);
 const state={tab:"project",first:0,scroll:0,cols:1,total:1,rows:[{key:"Kick.wav",sample_rate:48000,duration_seconds:2}]};
 await page.evaluate(s=>window.libraryUpdate(s),state);
 await page.getByRole("button",{name:/Kick.wav.*48000/}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"project",action:"inspect",key:"Kick.wav"});
 await page.evaluate(s=>window.libraryUpdate({...s,detail:{key:"Kick.wav"},groups:[{id:"t",info:{name:"Kick",regions:1},expanded:true,placements:[["r","Bar 1.1"]]}]}),state);
 await page.getByRole("button",{name:"Bar 1.1"}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({action:"region",key:"r"});
 await expect(page.getByRole("tab",{name:"Sample Editor"})).toHaveCount(0);
 await page.evaluate(()=>window.libraryUpdate({tab:"editor",controls:[{key:'ProcessAction("plugin_tail", 0)',kind:"plugin_tail",label:"Edit tail"}]}));
 await page.getByRole("combobox",{name:"Render settings"}).selectOption({label:"Edit tail"});
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"editor",label:"Edit tail"});
 await page.evaluate(()=>window.libraryUpdate({tab:"editor",controls:[],field:["plugin_tail","Tail","2"]}));
 await page.getByRole("textbox").fill("3");await page.getByRole("button",{name:"Apply",exact:true}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"field",kind:"plugin_tail",id:"Tail",value:"3"});
});

test("processing dock scales plugin values and keeps take actions below the scroll area",async({page})=>{
 await page.setViewportSize({width:250,height:315});
 await page.addInitScript(()=>{window.requests=[];window.ipc={postMessage:m=>window.requests.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve("libraries.html")).href);
 const controls=Array.from({length:18},(_,i)=>({key:"param"+i,kind:"plugin_param",label:"Test "+i,param:{key:"delay"+i,raw:.5,descriptor:{name:"Delay "+i,min:60,max:600,unit:"ms"}}}));
 for(const kind of ["play","stop","listen","place"])controls.push({key:kind,kind,index:0,label:kind});
 await page.evaluate(controls=>window.libraryUpdate({tab:"editor",source:"Ethereal Call.aif",chain:["vst3/PatchChatBucketDelay.vst3"],status:"ready",job:"test",controls}),controls);
 const entry=page.getByRole("spinbutton",{name:"Delay 0 value",exact:true});
 await expect(entry).toHaveValue("330"); await entry.fill("465");await entry.press("Enter");
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({key:"param0",raw:.75});
 await page.getByRole("slider",{name:"Delay 17",exact:true}).scrollIntoViewIfNeeded();
 const button=page.getByRole("button",{name:"Apply take…"});await expect(button).toBeInViewport();
 await button.click();await page.getByRole("button",{name:"place",exact:true}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({key:"place"});
});

test("drag follows the pointer, commits once and holds its value until host acknowledgement", async ({page})=>{
 await page.setViewportSize({width:290,height:480});
 await page.addInitScript(()=>{window.requests=[];window.ipc={postMessage:m=>window.requests.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve("libraries.html")).href);
 const state={tab:"editor",input:{region:"r"},ack:0,source:"Bass",chain:["test/Ladder"],controls:[{kind:"plugin_param",key:"p",param:{key:"cutoff",plugin:"test/Ladder",raw:0.2},label:"Cutoff"}]};
 await page.evaluate(s=>window.libraryUpdate(s),state);
 const track=page.locator(".dial-hit"), box=await track.boundingBox(), y=box.y+box.height/2;
 await page.mouse.move(box.x+box.width*.2,y);await page.mouse.down();
 await page.mouse.move(box.x+box.width*.8,y,{steps:18});
 const input=page.getByRole("spinbutton");
 expect(Number(await input.inputValue())).toBeGreaterThan(70);
 await page.evaluate(s=>window.libraryUpdate({...s,progress:25}),state);
 expect(Number(await input.inputValue())).toBeGreaterThan(70);
 await page.mouse.up();const value=await input.inputValue();
 const calls=await page.evaluate(()=>window.requests.filter(x=>x.raw!==undefined));
 expect(calls).toHaveLength(1);
 await page.evaluate(s=>window.libraryUpdate({...s,progress:30}),state);
 expect(await input.inputValue()).toBe(value);
 await page.evaluate(({s,c})=>window.libraryUpdate({...s,ack:c.seq,controls:[{...s.controls[0],param:{...s.controls[0].param,raw:c.raw}}]}),{s:state,c:calls[0]});
 expect(Number(await input.inputValue())).toBeCloseTo(+value,3);
});

test("one automation lane follows keyboard focus and switching lanes does not edit a take",async({page})=>{
 await page.addInitScript(()=>{window.requests=[];window.ipc={postMessage:m=>window.requests.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve("libraries.html")).href);
 const controls=["delay","feedback"].map(key=>({kind:"plugin_param",key,param:{key,raw:.5},label:key}));
 await page.evaluate(controls=>window.libraryUpdate({tab:"editor",source:"Loop",input:{asset:"loop"},chain:["Bucket Delay"],lanes:[{stage:0,name:"delay",mode:"step"},{stage:0,name:"feedback",mode:"smooth"}],controls}),controls);
 const pick=page.getByRole("combobox",{name:"Displayed parameter"});
 await page.getByRole("slider",{name:"feedback",exact:true}).focus();
 await expect(pick).toHaveValue('[0,"feedback"]');
 await pick.selectOption('[0,"delay"]');
 const events=await page.evaluate(()=>window.requests.filter(r=>r.op==="focus-param"||r.op==="editor"));
 expect(events.map(e=>[e.op,e.param])).toEqual([["focus-param","delay"],["focus-param","feedback"],["focus-param","delay"]]);
});

test("a newly selected source offers useful actions in a short dock",async({page})=>{
 await page.setViewportSize({width:288,height:207});
 await page.addInitScript(()=>{window.requests=[];window.ipc={postMessage:m=>window.requests.push(JSON.parse(m))}});
 await page.goto(pathToFileURL(resolve("libraries.html")).href);
 const state={tab:"editor",source:"Deep Dive Synth Bass 03.caf",bind:true,controls:[]};
 await page.evaluate(s=>window.libraryUpdate(s),state);
 await expect(page.getByRole("button",{name:"Apply take…"})).toHaveCount(0);
 await expect(page.getByRole("button",{name:"Add plug-in"})).toBeInViewport();
 await page.getByRole("button",{name:"Add plug-in"}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"bind",next:"plugins"});
 await page.getByRole("button",{name:"Sample tools"}).click();
 await page.evaluate(s=>window.libraryUpdate({...s,bind:false,controls:[{key:"hp",kind:"hpss",label:"Separate harmonic / percussive"}]}),state);
 await page.getByRole("button",{name:"Separate harmonic / percussive"}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"editor",key:"hp"});
});

test("lower editor uses the default shadcn tabs and follows the native selection", async ({ page }) => {
  await page.setViewportSize({ width: 198, height: 34 });
  await page.addInitScript(() => {
    window.lowerEditorTabs = true;
    window.tabRequests = [];
    window.ipc = { postMessage: message => window.tabRequests.push(JSON.parse(message)) };
  });
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  const update = active => page.evaluate(active => window.libraryUpdate({ tab: "lower-editor", active }), active);
  await update("harmony");
  await expect(page.getByRole("tablist", { name: "Lower editor" })).toHaveAttribute("data-variant", "default");
  const harmony = page.getByRole("tab", { name: "Harmony" });
  const sample = page.getByRole("tab", { name: "Sample Editor" });
  await expect(harmony).toHaveAttribute("aria-selected", "true");
  await harmony.focus();
  await page.keyboard.press("ArrowRight");
  await expect(sample).toBeFocused();
  await page.keyboard.press("Enter");
  expect(await page.evaluate(() => window.tabRequests.at(-1))).toEqual({ op: "lower-editor-tab", tab: "sample" });
  await update("sample");
  await expect(sample).toHaveAttribute("aria-selected", "true");
  if (process.env.FFRAMES_TAB_SCREENSHOT) {
    await sample.blur();
    await page.screenshot({ path: process.env.FFRAMES_TAB_SCREENSHOT, animations: "disabled" });
  }
});

test("folder indexing explains running, disabled and failed stages without leaving the folder", async ({page})=>{
  await page.setViewportSize({width:310,height:620});
  await page.addInitScript(()=>{window.ipc={postMessage:()=>{}}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>window.libraryUpdate(window.folderView={tab:"libraries",location:null,query:"",ack:0,
    cols:1,first:0,total:1,scroll:0,crumbs:["Libraries"],indexActive:{harmonic:true},indexing:{tags:"paused"},
    clapLibraries:{},harmonyLibraries:{drive:{enabled:true}},tagLibraries:{drive:{acoustic:true}},
    rows:[{name:"Drums",membership:"none",source:{library:"drive",path:"Drums"},
      folder_progress:{state:"working",total:100,metadata:100,analyzed:99,analysis_failed:1,
        analysis_error:"Kick.wav · Decode failed",harmonic:{ready:38,total:100,active_source:"Snare.wav"}}}]
  }));
  const footer=page.getByRole("contentinfo",{name:"Library indexing"});
  await expect(footer).toBeVisible();
  const initialBox=await footer.boundingBox();
  const row=page.locator(".main"); await expect(page.locator(".index-status")).toContainText("Harmony · 38%");
  await row.hover();
  await expect(footer.locator("header")).toHaveText("DrumsIndexing");
  await page.getByRole("button",{name:"Index details for Drums"}).click();
  const card=page.locator(".index-card");await expect(card).toBeVisible();
  for (const txt of ["CLAP embeddings","Off for library","Kick.wav · Decode failed","Snare.wav","38 / 100 ready","Paused"])
    await expect(card).toContainText(txt);
  const box=await card.boundingBox(); expect(box.x).toBeGreaterThanOrEqual(0);expect(box.x+box.width).toBeLessThanOrEqual(311);
  await expect(page.locator(".scroll")).toBeVisible();
  expect((await page.locator(".scroll").boundingBox()).y + (await page.locator(".scroll").boundingBox()).height).toBeLessThanOrEqual(box.y);
  if (process.env.FFRAMES_INDEX_CARD_CAPTURE) await page.screenshot({path:process.env.FFRAMES_INDEX_CARD_CAPTURE});
  await page.evaluate(()=>{
    const v=window.folderView, r=v.rows[0];
    window.libraryUpdate({...v,rows:[],first:12,total:50,indexDetail:{...r,folder_progress:{
      ...r.folder_progress,harmonic:{ready:45,total:100,active_source:"Hat.wav"}}}});
  });
  await expect(card).toContainText("45 / 100 ready");
  await expect(footer.getByRole("button")).toHaveCount(0);
  await expect(footer).toBeVisible();
  expect(await footer.boundingBox()).toEqual(initialBox);
  await expect(card).toBeVisible();
});

test("a delayed index snapshot cannot undo a newer scroll gesture",async({page})=>{
  await page.setViewportSize({width:310,height:420});
  await page.addInitScript(()=>{window.ipc={postMessage:raw=>{const m=JSON.parse(raw);if(m.op==="scroll")window.lastScroll=m;}}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    window.state={tab:"libraries",location:{library:"drive",path:"Samples"},query:"",ack:0,scrollAck:0,
      cols:1,first:0,total:5000,scroll:0,crumbs:["Libraries","Samples"],rows:[]};
    window.libraryUpdate(window.state);
  });
  await page.locator(".scroll").evaluate(e=>{e.scrollTop=2200});
  await expect.poll(()=>page.evaluate(()=>window.lastScroll?.y)).toBe(2200);
  await page.evaluate(()=>window.libraryUpdate({...window.state,location:{...window.state.location},scroll:50}));
  await expect.poll(()=>page.locator(".scroll").evaluate(e=>e.scrollTop)).toBe(2200);
  await page.evaluate(()=>window.libraryUpdate({...window.state,scrollAck:window.lastScroll.seq,scroll:100}));
  await expect.poll(()=>page.locator(".scroll").evaluate(e=>e.scrollTop)).toBe(100);
});
