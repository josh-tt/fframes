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
  await page.addInitScript(()=>{window.ipc={postMessage:raw=>{window.lastIndexRequest=JSON.parse(raw)}}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>window.libraryUpdate(window.folderView={tab:"libraries",location:null,query:"",ack:0,
    cols:1,first:0,total:1,scroll:0,crumbs:["Libraries"],scopes:{libraries:{drive:["tags"]}},indexing:{tags:"paused"},
    clapLibraries:{},harmonyLibraries:{drive:{enabled:true}},tagLibraries:{drive:{acoustic:true}},
    rows:[{name:"Drums",membership:"none",source:{library:"drive",path:"Drums"},
      folder_progress:{state:"working",total:100,metadata:100,analyzed:99,analysis_failed:1,
        analysis_error:"Kick.wav · Decode failed",derived:{total:100,ready:25},harmonic:{ready:38,total:100,active_source:"Snare.wav"}}}]
  }));
  const footer=page.getByRole("contentinfo",{name:"Library indexing"});
  await expect(footer).toBeVisible();
  const initialBox=await footer.boundingBox();
  const row=page.locator(".main"); await expect(page.locator(".index-status")).toContainText("38%");
  await row.hover();
  await expect(footer.locator("header")).toHaveText("drive / Drums");

  const card=page.locator(".index-card");await expect(card).toBeVisible();
  for (const txt of ["CLAP embeddings","Off","Kick.wav · Decode failed","Snare.wav","38 / 100 ready","Paused"])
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
  await expect(card.locator("section").filter({hasText:"CLAP embeddings"})).toContainText("Enable for library");
  await card.locator("summary").filter({hasText:"Derived tags"}).click();
  await footer.getByRole("button",{name:"Resume Derived tags · drive"}).click();
  expect(await page.evaluate(()=>window.lastIndexRequest)).toEqual({op:"index-control",library:"drive",group:"tags",operation:"resume"});
  await expect(footer.getByRole("button",{name:"Pause Discovery and metadata · drive"})).toHaveCount(0);

  await page.getByRole("button",{name:"Pause all indexing"}).click();
  expect(await page.evaluate(()=>window.lastIndexRequest)).toEqual({op:"index-control",group:"all",operation:"pause"});
  await page.evaluate(()=>{
    const v=window.folderView,r=v.rows[0];
    window.libraryUpdate({...v,indexing:{tags:"enabled"},tagStatus:"idle",clapLibraries:{drive:{files:false,hits:false,vectors:7}},rows:[{...r,folder_progress:{...r.folder_progress,derived:{total:100,ready:99},semantic:{cached_only:true,total:100,ready:5}}}]});
  });
  const tags = card.locator("section").filter({hasText:"Derived tags"});
  await expect(tags).toContainText("Incomplete");
  await expect(tags).toContainText("1 awaiting tags");
  const cached = card.locator("section").filter({hasText:"CLAP embeddings"});
  await expect(cached).toContainText("5 / 100 ready");
  await expect(cached).not.toContainText("pending");
  await expect(cached.getByRole("button")).toHaveCount(0);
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

for (const width of [212,436]) {
  test(`index footer keeps its rows and controls still at ${width}px`, async ({page})=>{
    await page.setViewportSize({width,height:1000});
    await page.goto(pathToFileURL(resolve("libraries.html")).href);
    await page.evaluate(()=>{
      window.updateFooter=long=>window.libraryUpdate({tab:"libraries",cols:1,first:0,total:1,crumbs:["Libraries"],indexing:{analysis:long?"paused":"enabled"},
        rows:[{name:long?"Long library name ".repeat(20):"Kit",membership:"none",source:{library:"drive",path:""},folder_progress:{total:120380,analyzed:long?118735:9,analysis_error:long?"Loops/Deep/Construction/Very long filename.wav · Could not open audio container":null}}]});
      window.updateFooter(false);
    });
    const foot=page.locator(".index-footer");
    await expect(foot.locator("header strong")).toHaveText("Kit");
    await page.evaluate(()=>document.fonts.ready);
    const boxes=()=>foot.locator("section,section button").evaluateAll(nodes=>nodes.map(n=>n.getBoundingClientRect().toJSON()));
    await foot.locator("summary").filter({hasText:"Audio analysis"}).click();
    const before=await boxes();
    await page.evaluate(()=>window.updateFooter(true));
    await expect(foot.locator(".index-detail").filter({hasText:"Very long filename.wav"})).toBeVisible();
    expect(await boxes()).toEqual(before);
  });
}

for (const width of [230, 390, 1440]) {
  test(`folder progress keeps its place between files at ${width}px`, async ({page}) => {
    await page.setViewportSize({width, height:620});
    await page.addInitScript(() => { window.ipc = {postMessage() {}} });
    await page.goto(pathToFileURL(resolve("libraries.html")).href);
    const update = (ready, file, mode = "enabled") => page.evaluate(([ready, file, mode]) => {
      window.libraryUpdate({tab:"libraries", cols:1, first:0, total:1, scroll:0,
        query:"", crumbs:["Libraries"], indexing:{harmonic:mode},
        rows:[{name:"native-access-content", membership:"full", source:{library:"drive",path:""},
          folder_progress:{total:100, metadata:100, analyzed:99, analysis_failed:1,
            harmonic:{ready, total:100, active_source:file}}}]});
    }, [ready,file,mode]);
    const status = page.locator(".index-status");
    const checkbox = page.getByRole("checkbox");
    await update(9,"Clap.wav");
    await expect(status).toHaveText("9%");
    await checkbox.focus();
    const geometry = () => Promise.all([page.locator(".main"),status,checkbox].map(e=>e.boundingBox()));
    const before = await geometry();
    for (const [ready,file] of [[9,null],[10,"Kick.wav"],[10,null],[84,"Snare.wav"]]) {
      await update(ready,file);
      await expect(status).toHaveText(file ? `${ready}%` : "");
      expect(await geometry()).toEqual(before);
      await expect(checkbox).toBeFocused();
    }
    await update(84,null,"paused");
    await expect(status).not.toContainText("84%");
    expect(await geometry()).toEqual(before);
  });
}

test("folder rows distinguish local Harmony coverage from a global Audio analysis pause", async ({page})=>{
  await page.addInitScript(()=>{window.ipc={postMessage(){}}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    const folder=(name,ready,file=null)=>({name,membership:"full",source:{library:"drive",path:name},
      folder_progress:{total:160,metadata:160,analyzed:160,harmonic:{total:160,ready,active_source:file}}});
    window.libraryUpdate({tab:"libraries",cols:1,first:0,total:3,location:{library:"drive",path:""},
      scroll:0,query:"",crumbs:["Libraries","drive"],indexing:{analysis:"paused",semantic:"paused"},
      clapLibraries:{drive:{files:true}},tagLibraries:{},harmonyLibraries:{drive:{enabled:true}},
      rows:[folder("80s New Wave Library",160),folder("Working",83,"Snare.wav"),folder("Later",0)]});
  });
  await expect(page.locator(".index-status")).toHaveText(["","51%",""]);
  const audio=page.locator(".index-card section").filter({hasText:"Audio analysis"});
  await expect(audio.locator(".index-check")).toBeVisible();
  await expect(audio.locator("summary")).toBeVisible();
});

test("Logic footer separates a completed error from global pause and enables the pinned library", async ({page})=>{
  await page.addInitScript(()=>{window.ipc={postMessage:raw=>window.lastMessage=JSON.parse(raw)}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>window.libraryUpdate({tab:"libraries",cols:1,total:1,first:0,scroll:0,query:"",crumbs:["Libraries"],
    indexing:{analysis:"paused"},harmonyInstalled:true,harmonyLibraries:{},rows:[{name:"Logic",source:{library:"logic",path:""},membership:"none",
    folder_progress:{total:38806,analyzed:38805,analysis_failed:1,analysis_error:"Modulated Sine SW.caf · No finite audio buffer"}}]}));
  const audio=page.locator(".index-card section").filter({hasText:"Audio analysis"});
  await expect(audio.locator("summary")).toContainText("1 failed");
  await expect(audio.getByText("Retry 1 failed")).toBeHidden();
  await expect(audio).not.toContainText("Paused");
  await audio.locator("summary.index-heading").click();
  await page.getByText("Retry 1 failed",{exact:true}).click();
  expect(await page.evaluate(()=>window.lastMessage)).toEqual({op:"retry-index-stage",library:"logic",group:"audio"});
  await page.locator("summary").filter({hasText:"Harmony"}).click();
  await page.getByRole("button",{name:"Enable Harmony for this library"}).click();
  expect(await page.evaluate(()=>window.lastMessage)).toEqual({op:"enable-folder-harmony",library:"logic"});
});

test("paused CLAP shows saved library coverage without attributing it to a subfolder", async ({page})=>{
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    const view={tab:"libraries",query:"",ack:0,cols:1,first:0,total:1,scroll:0,crumbs:["Libraries"],
      clapLibraries:{drive:{files:true,hits:false,indexed:37,errors:2,pending:61}},indexing:{semantic:"paused"}};
    window.showCoverage=(path,semantic)=>window.libraryUpdate({...view,location:path?{library:"drive",path:""}:null,rows:[{name:"Samples",membership:"none",
      source:{library:"drive",path},folder_progress:{total:path?5:100,semantic}}]});
    window.showCoverage("");
  });
  const stage=page.locator(".index-card section").filter({hasText:"CLAP embeddings"});
  await expect(stage).toContainText("37 / 100 ready");
  await expect(stage).toContainText("2 failed");
  await page.evaluate(()=>window.showCoverage("Drums"));
  await expect(stage).toContainText("Library total · 37 / 100 ready");
  await page.evaluate(()=>window.showCoverage("Drums",{ready:4,total:5}));
  await expect(stage).toContainText("4 / 5 ready");
  await expect(stage).not.toContainText("Library total");
});

test("global, library and stage buttons send distinct scopes", async ({page})=>{
  await page.addInitScript(()=>{window.ipc={postMessage:raw=>window.lastMessage=JSON.parse(raw)}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>window.libraryUpdate({tab:"libraries",cols:1,first:0,total:1,scroll:0,query:"",crumbs:["Libraries"],
    scopes:{global:true,libraries:{alpha:["semantic"]}},libraryNames:{alpha:"Alpha"},
    stageReports:{alpha:[{name:"Metadata",mode:"catalog",status:"Queued"},{name:"CLAP embeddings",mode:"semantic",enabled:true,status:"Paused",data:{total:100,ready:37},total:100,ready:37}]},
    rows:[{name:"Alpha",membership:"full",source:{library:"alpha",path:""},folder_progress:{total:100}}]}));
  await page.locator("summary").filter({hasText:"CLAP embeddings"}).click();
  for (const [label,payload] of [
    ["Resume all indexing",{group:"all",operation:"resume"}],
    ["Pause library · Alpha",{library:"alpha",group:"all",operation:"pause"}],
    ["Resume CLAP embeddings · Alpha",{library:"alpha",group:"semantic",operation:"resume"}],
  ]) {
    await page.getByRole("button",{name:label,exact:true}).click();
    expect(await page.evaluate(()=>window.lastMessage)).toEqual({op:"index-control",...payload});
  }
});

test("new folders appear during discovery and hand off to the catalog once", async ({page}) => {
  await page.setViewportSize({width: 245, height: 530});
  await page.addInitScript(() => {window.ipc = {postMessage() {}}});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  const root = "/Volumes/Packs/Very long sample collection that should truncate";
  const state = {query:"",ack:0,location:null,selected:null,pending:false,error:null,scroll:0,grid:false,cols:1,total:0,crumbs:["Libraries"],first:0,rows:[],libraryNames:{}};
  const show = (phase, changes={}) => page.evaluate(data => window.libraryUpdate(data),
    {...state,scans:{newpack:{root,state:phase,error:phase==="failed"?"Drive offline":null}},...changes});
  await show("scanning");
  const row=page.locator(".registrations");
  await expect(row).toContainText("Discovering files…");
  await expect(page.locator(".section .count")).toHaveText("1");
  await expect(page.getByText("No folder in this view.")).toHaveCount(0);
  await expect(page.getByText("No matches")).toHaveCount(0);
  expect(await row.evaluate(e=>e.scrollWidth<=e.clientWidth)).toBeTruthy();
  await page.screenshot({path:"/tmp/ff-registration.png"});
  await show("paused");
  await expect(row).toContainText("Scan paused");
  await show("failed");
  await expect(row.locator("[title='Drive offline']")).toContainText("Scan failed");
  const name=root.split("/").at(-1);
  await show("scanning",{libraryNames:{newpack:name},total:1,rows:[{name,source:{library:"newpack",path:""},membership:"all",metadata_summary:""}]});
  await expect(row).toHaveCount(0);
  await expect(page.getByText(name,{exact:true}).first()).toBeVisible();
});

test("library cards keep names and progress on separate lines across sidebar widths", async ({page}) => {
  await page.addInitScript(() => {
    window.requests = [];
    window.ipc = { postMessage: m => window.requests.push(JSON.parse(m)) };
  });
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.waitForFunction(() => !!window.libraryUpdate);
  for (const [width, cols] of [[240, 1], [410, 2], [620, 2]]) {
    await page.setViewportSize({width, height: 940});
    await page.evaluate(cols => {
      const rows = ["Alchemy Samples with a very long name", "Bass", "Brass", "Drums & Percussion", "Guitar", "Vocal take 03.wav"].map((name, i) => ({
        name, source: {library:"drive", path:name},
        membership: i === 5 ? null : i === 1 ? "full" : "none",
        metadata_summary: "120 BPM · A minor · Stereo",
        folder_progress: i === 5 ? null : {total:100, metadata:100, analyzed:100, harmonic:{total:100,ready:i ? 100 : 84}},
      }));
      window.libraryUpdate({tab:"libraries",query:"",ack:0,location:null,selected:null,scroll:0,
        grid:true,cols,first:0,total:rows.length,rows,crumbs:["Libraries"],libraryNames:{drive:"Logic"}});
    }, cols);
    await expect(page.locator(".stripe").first().locator(".entry")).toHaveCount(cols);
    await expect(page.locator(".entry")).toHaveCount(6);
    for (const card of await page.locator(".entry").all()) {
      const box = await card.boundingBox();
      const title = await card.locator(".title").boundingBox();
      const detail = await card.locator(".index-status, .summary").boundingBox();
      expect(title.y + title.height).toBeLessThanOrEqual(detail.y + 1);
      expect(detail.y + detail.height).toBeLessThanOrEqual(box.y + box.height);
      expect(title.x + title.width).toBeLessThanOrEqual(box.x + box.width);
      expect(box.height).toBe(86);
    }
    await page.screenshot({path:test.info().outputPath("cards-"+width+".png")});
  }
  await page.getByRole("checkbox").first().click();
  await page.locator(".main").nth(1).click();
  expect(await page.evaluate(() => window.requests.filter(m => ["include","folder"].includes(m.op)).map(m=>m.op))).toEqual(["include","folder"]);
});

test("index divider resizes and disabled stages enable the pinned library", async ({page})=>{
  await page.setViewportSize({width:330,height:1000});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    window.ipc={postMessage:raw=>window.lastMessage=JSON.parse(raw)};
    window.libraryUpdate({tab:"libraries",cols:1,first:0,total:1,scroll:0,query:"",crumbs:["Libraries"],
      rows:[{name:"Pack",source:{library:"drive",path:""},membership:"none"}],
      stageReports:{drive:[{name:"File discovery",status:"Catalog available",lastScan:1735689600},
        {name:"CLAP embeddings",mode:"semantic",status:"Off for library"},
        {name:"Derived tags",mode:"tags",status:"Off for library"}]}});
  });
  const footer=page.locator(".index-footer");
  const divider=page.getByRole("separator",{name:"Resize indexing details"});
  const before=await footer.boundingBox();
  await divider.hover();
  await page.mouse.down();
  await page.mouse.move(150,before.y-100);
  await page.mouse.up();
  expect((await footer.boundingBox()).height).toBeGreaterThan(before.height+80);
  await footer.locator("summary").first().click();
  await expect(footer.getByText(/Last library scan/)).not.toContainText("Not recorded");
  for(const [name,stage] of [["CLAP embeddings","clap"],["Derived tags","tags"]]){
    const row=footer.locator("section").filter({hasText:name});
    await row.locator("summary").click();
    await expect(row.getByRole("button")).toHaveCount(1);
    await row.getByText("Enable for library").click();
    expect(await page.evaluate(()=>window.lastMessage)).toEqual({op:"enable-folder-"+stage,library:"drive"});
  }
});

test("status clicks preserve disclosures across pointer travel and scrolling",async({page})=>{
  await page.setViewportSize({width:350,height:850});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    const rows=Array.from({length:50},(_,i)=>({name:"Pack "+i,membership:"none",source:{library:"p"+i,path:""},
      folder_progress:{total:100,metadata:100,analyzed:100,harmonic:{ready:100,total:100}}}));
    window.libraryUpdate({tab:"libraries",cols:1,first:0,total:rows.length,rows,scroll:0,query:"",crumbs:["Libraries"],
      clapLibraries:{},tagLibraries:{}});
  });
  const title=page.locator(".index-footer strong");
  const harmony=page.locator("details").filter({hasText:"Harmony"});
  await harmony.locator("summary").click();
  const before=await harmony.boundingBox();
  const entries=page.locator(".entry");
  await entries.nth(1).locator(".index-status").click();

  await expect(title).toHaveText("Pack 1");
  await expect(harmony).toHaveAttribute("open","");
  expect(await harmony.boundingBox()).toEqual(before);
  await entries.nth(3).hover();
  await page.waitForTimeout(180);
  await expect(title).toHaveText("Pack 1");
  await page.mouse.wheel(0,300);
  await page.waitForTimeout(400);
  await expect(title).toHaveText("Pack 1");
  await expect(harmony).toHaveAttribute("open","");
});

test("opening a folder keeps its own report until a child status is clicked",async({page})=>{
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    const folder=path=>({name:path||"Pack",source:{library:"pack",path},membership:"none",folder_progress:{total:8,metadata:8,analyzed:8}});
    const parent=folder("");
    const view={tab:"libraries",cols:1,first:0,total:1,rows:[parent],scroll:0,query:"",crumbs:["Libraries"],libraryNames:{pack:"Pack"}};
    window.ipc={postMessage:raw=>{
      if(JSON.parse(raw).op==="folder") window.libraryUpdate({...view,location:parent.source,currentFolder:parent,rows:[folder("Drums")],crumbs:["Libraries","Pack"]});
    }};
    window.libraryUpdate(view);
  });
  await page.locator(".main").click();
  await expect(page.locator(".main")).toContainText("Drums");
  await page.waitForTimeout(160);
  await expect(page.locator(".index-footer strong")).toHaveText("Pack");
  await page.locator(".index-status").click();
  await expect(page.locator(".index-footer strong")).toHaveText("Pack / Drums");
});

test("status icons distinguish checking, failures and completion and refresh the inspected library",async({page})=>{
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    window.ipc={postMessage:raw=>window.lastMessage=JSON.parse(raw)};
    const rows=["A","B","C"].map(name=>({name,source:{library:name,path:""},membership:"none"}));
    const stageReports={A:[{name:"Metadata",status:"Checking saved results"}],
      B:[{name:"Metadata",status:"Finished with errors",failed:1,total:10,ready:9}],
      C:[{name:"Metadata",status:"Up to date",total:10,ready:10}]};
    window.libraryUpdate({tab:"libraries",cols:1,first:0,total:3,rows,stageReports,query:"",scroll:0,crumbs:["Libraries"]});
  });
  const icons=page.locator(".index-status");
  await expect(icons.nth(0).locator(".index-spinner")).toBeVisible();
  await expect(icons.nth(1).locator(".index-warning")).toBeVisible();
  await expect(icons.nth(2).locator(".index-check")).toBeVisible();
  await icons.nth(1).click();
  await icons.nth(2).hover();
  await page.waitForTimeout(160);
  await page.getByRole("button",{name:"Refresh library · B"}).click();
  expect(await page.evaluate(()=>window.lastMessage)).toEqual({op:"refresh-library",library:"B"});
});

test("long library breadcrumbs reserve one line for the current folder and count",async({page})=>{
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  const name="Logic Pro Library.bundle ".repeat(8).trim();
  await page.evaluate(name=>window.libraryUpdate({tab:"libraries",cols:1,first:0,total:11,rows:[],scroll:0,query:"",
    location:{library:"id",path:"Samples"},crumbs:["Libraries",name,"Samples"]}),name);
  for(const width of [220,360,550]){
    await page.setViewportSize({width,height:700});
    const link=page.getByTitle(name);
    expect(await link.evaluate(el=>el.scrollWidth>el.clientWidth)).toBe(true);
    const current=await page.getByTitle("Samples").boundingBox();
    const count=await page.locator(".count").boundingBox();
    expect(current.y).toBe((await link.boundingBox()).y);
    expect(current.x+current.width).toBeLessThanOrEqual(count.x);
    expect(count.x+count.width).toBeLessThanOrEqual(width);
  }
});

test("footer refresh stays beside pause and resume and deduplicates pending discovery", async ({page})=>{
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.setViewportSize({width:280,height:700});
  await page.evaluate(()=>{
    window.ipc={postMessage:raw=>window.lastMessage=JSON.parse(raw)};
    window.updateScan=(state,held)=>window.libraryUpdate({tab:"libraries",cols:1,first:0,total:1,
      rows:[{name:"Pack",source:{library:"pack",path:""},membership:"none"}],libraryNames:{pack:"Pack"},
      scopes:{libraries:{pack:held?["all"]:[]}},scans:{pack:{state}},
      stageReports:{pack:[{name:"Audio analysis",mode:"analysis",status:held?"Paused":"Running",total:100,ready:10}]},
      query:"",scroll:0,crumbs:["Libraries"]});
    window.updateScan("ready",false);
  });
  const refresh=page.getByRole("button",{name:"Refresh library · Pack"});
  await expect(page.getByRole("button",{name:"Pause library · Pack"})).toBeVisible();
  await refresh.click();
  expect(await page.evaluate(()=>window.lastMessage)).toEqual({op:"refresh-library",library:"pack"});
  for(const state of ["queued","scanning","paused"]){
    await page.evaluate(state=>window.updateScan(state,state==="paused"),state);
    await expect(refresh).toBeDisabled();
  }
  await expect(page.getByRole("button",{name:"Resume library · Pack"})).toBeVisible();
  await page.evaluate(()=>window.updateScan("ready",true));
  await expect(refresh).toBeEnabled();
});

test("idle coverage gaps never imply queued work or enable Pause",async({page})=>{
  await page.setViewportSize({width:332,height:780});
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>{
    window.updateJobs=(ids,status,global=false)=>window.libraryUpdate({
      tab:"libraries",cols:1,first:0,total:1,query:"",scroll:0,crumbs:["Libraries"],
      rows:[{name:"Logic",membership:"full",source:{library:"logic",path:""}}],
      libraryNames:{logic:"Logic"},scopes:{global},pausableLibraries:ids,
      stageReports:{logic:[
        {name:"Metadata",mode:"catalog",status:"Up to date"},
        {name:"CLAP embeddings",mode:"semantic",status:"Finished with errors",failed:2},
        {name:"Derived tags",mode:"tags",status,total:38806,ready:38804,
          waiting:status==="Remaining"?2:0,unavailable:status==="Finished without evidence"?2:0}
      ]}
    });
    window.updateJobs([],"Finished without evidence");
  });
  const tags=page.locator("summary").filter({hasText:"Derived tags"});
  await expect(tags).toContainText("2 unavailable");
  await tags.click();
  await expect(page.locator(".index-card")).toContainText("38,804 / 38,806 ready");
  await expect(page.getByRole("button",{name:/^Pause/})).toHaveCount(0);
  const refresh=page.getByRole("button",{name:"Refresh library · Logic"});
  await expect(refresh).toBeEnabled();
  const search=page.getByLabel("Search libraries",{exact:true});
  const before=await search.boundingBox();
  await page.evaluate(()=>window.updateJobs(["offscreen"],"Remaining"));
  await expect(tags).toContainText("Incomplete");
  await expect(page.locator(".index-footer")).not.toContainText("Queued");
  await expect(page.getByRole("button",{name:"Pause all indexing"})).toBeVisible();
  await expect(page.locator(".index-footer").getByRole("button",{name:/^Pause/})).toHaveCount(0);
  expect(await search.boundingBox()).toEqual(before);
  await page.evaluate(()=>window.updateJobs(["logic"],"Queued"));
  await expect(page.getByRole("button",{name:"Pause library · Logic"})).toBeVisible();
  await page.evaluate(()=>window.updateJobs([],"Waiting for global resume",true));
  await expect(page.getByRole("button",{name:"Resume all indexing"})).toBeVisible();
  await expect(refresh).toBeEnabled();
});

test("project media scrolls locally and ignores late scroll and search replies", async ({ page }) => {
  await page.setViewportSize({width:330,height:640});
  await page.addInitScript(() => {
    window.requests = [];
    window.ipc = { postMessage: m => window.requests.push(JSON.parse(m)) };
  });
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(() => {
    window.state = {tab:"project", first:0, scroll:0, scrollAck:0, ack:0, total:10000, cols:1};
    window.libraryUpdate(window.state, Array.from({length:10000}, (_,i)=>({key:"File "+i,missing:true})));
  });
  const list = page.getByLabel("Project audio files");
  for (const index of [200, 9700]) {
    await list.evaluate((el,i)=>el.scrollTop=44*i,index);
    await expect(page.getByText("File "+index,{exact:true})).toBeVisible();
  }
  await page.evaluate(()=>window.libraryUpdate({...window.state, scroll:8800, scrollAck:1}));
  await expect(list).toHaveJSProperty("scrollTop",44*9700);
  expect(await page.locator(".project-file").count()).toBeLessThan(30);
  expect(await page.evaluate(()=>window.requests.some(m=>m.op==="range"))).toBe(false);
  const search = page.getByLabel("Search project media");
  await search.fill("Fi");
  await search.fill("File 5");
  await page.evaluate(()=>window.libraryUpdate({...window.state,query:"Fi",ack:1}));
  await expect(search).toHaveValue("File 5");
  await page.evaluate(()=>window.libraryUpdate({...window.state,query:"File 5",ack:2,scrollAck:2,total:1},[{key:"File 5",missing:true}]));
  await expect(page.getByText("File 5",{exact:true})).toBeVisible();
  await expect(list).toHaveJSProperty("scrollTop",0);
});

test("library type filter preserves search text and reports pending results", async ({page}) => {
  await page.setViewportSize({width:330,height:640});
  await page.addInitScript(()=>{
    window.requests=[];
    window.ipc={postMessage:m=>window.requests.push(JSON.parse(m))};
  });
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  await page.evaluate(()=>window.libraryUpdate({tab:"libraries",kind:"any",query:"Kick",pending:true,total:0,first:0,rows:[],crumbs:["Libraries"],scroll:0,ack:0}));
  await expect(page.getByLabel("Searching",{exact:true})).toBeVisible();
  for (const label of ["Folders","Files","Any Type"]) {
    await page.getByRole("button",{name:/Search type/}).click();
    await page.getByRole("menuitemradio",{name:label}).click();
    await expect(page.getByLabel("Search libraries")).toHaveValue("Kick");
    expect(await page.evaluate(()=>window.requests.filter(m=>m.op==="query").at(-1))).toMatchObject({q:"Kick",kind:label.split(" ")[0].toLowerCase()});
  }
});

test("leaving search to audition the first result keeps the query and rows intact", async ({page}) => {
  await page.setViewportSize({width:330,height:680});
  await page.addInitScript(() => {
    window.requests = [];
    const s = {tab:"libraries",scroll:0,first:0,cols:1,ack:0,focus:false,query:"",kind:"files",rows:[],total:0,crumbs:["Libraries"]};
    window.ipc = {postMessage(raw) {
      const m = JSON.parse(raw);
      window.requests.push(m);
      if (m.op === "focus") s.focus = m.active;
      if (m.op === "query") {
        Object.assign(s,{query:m.q,ack:m.seq,pending:true});
        setTimeout(()=>{
          const range = window.requests.filter(r=>r.op==="range").at(-1);
          const rows = Array.from({length:range.last}, (_,i)=>({
            name:"kick"+i+".wav",source:{library:"drums",path:"kick"+i+".wav"},metadata_summary:"Audio"
          }));
          window.libraryUpdate({...Object.assign(s,{rows,total:4000,pending:false})});
        },50);
      }
      if (["focus","query","ready"].includes(m.op)) queueMicrotask(()=>window.libraryUpdate({...s}));
    }};
  });
  await page.goto(pathToFileURL(resolve("libraries.html")).href);
  const search = page.getByLabel("Search libraries");
  await expect(search).toHaveAttribute("autocorrect","off");
  await expect(search).toHaveAttribute("autocapitalize","none");
  await search.fill("kick");
  const first = page.getByText("kick0.wav",{exact:true});
  await expect(page.getByText("kick2.wav",{exact:true})).toBeVisible();
  const original = await first.elementHandle();
  await first.click();
  await expect(search).toHaveValue("kick");
  expect(await original.evaluate(el=>el.isConnected)).toBe(true);
  expect(await page.evaluate(()=>window.requests.filter(m=>["query","listen"].includes(m.op)).map(m=>m.op))).toEqual(["query","listen"]);
});
