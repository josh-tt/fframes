import { test, expect } from "@playwright/test";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
for (const width of [260, 420])
  test(
    "composer, queue, and read-only plan at " + width + "px",
    async ({ page }) => {
      await page.setViewportSize({ width, height: 460 });
      await page.addInitScript(() => {
        window.calls = [];
        const history = { turns: [], paused: false };
        window.ipc = {
          postMessage(raw) {
            const cmd = JSON.parse(raw);
            window.calls.push(cmd);
            if (cmd.command === "send_agent_message")
              history.turns.push({
                ...cmd,
                refs: { selected: [], tracks: {}, cycle: null },
                id: "t" + history.turns.length,
                status: history.turns.length ? "queued" : "running",
                answer: "",
                affected: [],
                activity: [],
              });
            if (cmd.command === "remove_queued_agent_message")
              history.turns.pop();
            if (cmd.command === "send_agent_message")
              queueMicrotask(() => window.agentSubmitted(true));
            queueMicrotask(() =>
              window.agentState({
                history: structuredClone(history),
                tracks: ["A1 Kick", "A2 Snare"],
              })
            );
          },
        };
      });
      await page.goto(pathToFileURL(resolve("bundle.html")).href);
      const message = page.getByRole("textbox", {
        name: "Message",
        exact: true,
      });
      await page.getByRole("button", { name: "Plan", exact: true }).click();
      await message.fill("@");
      const options = page.getByRole("listbox", { name: "References" });
      await message.press("ArrowDown");
      await expect(options.getByRole("option", { selected: true })).toHaveText(
        "@cycle"
      );
      await message.press("Enter");
      await expect(message).toHaveValue("@cycle ");
      await expect(options).toHaveCount(0);
      await message.fill("@A");
      await options.getByRole("option", { name: /A2.*Snare/ }).click();
      await expect(message).toHaveValue("@A2 ");
      await message.fill("@");
      await message.press("Escape");
      await expect(options).toHaveCount(0);
      await message.fill("@unknown");
      await expect(options).toHaveCount(0);
      await message.fill("inspect @A");
      await message.press("Tab");
      await expect(message).toHaveValue("inspect @A1 ");
      await page.evaluate(() => document.fonts.ready);
      const model = page.getByRole("button", { name: /Provider and model/ });
      const idle = await model.boundingBox();
      await message.press("Enter");
      await expect(
        page.getByRole("button", { name: "Stop", exact: true })
      ).toBeVisible();
      const running = await model.boundingBox();
      const queue = await page.getByRole("button", { name: "Queue message", exact: true }).boundingBox();
      expect(running.x).toBeCloseTo(idle.x, 0);
      expect(running.y + running.height / 2).toBeCloseTo(queue.y + queue.height / 2, 0);
      expect(queue.x - running.x - running.width).toBeGreaterThanOrEqual(0);
      expect(queue.x - running.x - running.width).toBeLessThanOrEqual(8);
      await message.fill("second");
      await message.press("Shift+Enter");
      await message.press("x");
      await message.press("Enter");
      await expect(
        page.getByRole("button", { name: "Remove queued message" })
      ).toBeVisible();
      await page.getByRole("button", { name: "Edit", exact: true }).click();
      await expect(message).toHaveValue("second\nx");
      await page.getByRole("button", { name: "Cancel", exact: true }).click();
      await page.getByRole("button", { name: "Remove queued message" }).click();
      await page.getByRole("button", { name: "Provider and model" }).click();
      await expect(
        page.getByRole("menuitemradio", { name: "Claude default" })
      ).toBeVisible();
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth)
      ).toBeLessThanOrEqual(width);
      expect(
        await page.evaluate(
          () => window.calls.find(c => c.command === "send_agent_message").plan
        )
      ).toBe(true);
    }
  );

test("stored plan, activity and undo retain their native actions", async ({
  page,
}) => {
  await page.addInitScript(() => {
    window.calls = [];
    window.ipc = {
      postMessage(raw) {
        const cmd = JSON.parse(raw);
        window.calls.push(cmd);
        if (cmd.command === "get_agent_chat")
          window.agentState({
            history: {
              turns: [
                {
                  id: "turn",
                  text: "Inspect @cycle",
                  provider: "claude",
                  status: "complete",
                  plan: true,
                  answer: "Try the **bridge**.",
                  activity: ["Read timeline"],
                  affected: [],
                  refs: {
                    selected: [],
                    tracks: {},
                    cycle: { start_seconds: 1, end_seconds: 3 },
                  },
                },
              ],
            },
            undo: "turn",
          });
      },
    };
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await expect(page.getByText("bridge", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Activity · 1" }).click();
  await expect(page.getByText("Read timeline")).toBeVisible();
  const implement = page.getByRole("button", { name: "Implement" });
  expect(
    await implement.evaluate(el => getComputedStyle(el).borderTopWidth)
  ).toBe("1px");
  expect(
    await implement.evaluate(el => getComputedStyle(el.closest("article")).gap)
  ).toBe("16px");
  await expect(page.locator("html")).toHaveClass(/dark/);
  await implement.evaluate(() => document.fonts.ready);
  expect(
    await implement.evaluate(el => ({
      size: getComputedStyle(el).fontSize,
      inter: [...document.fonts].some(
        f => f.family.includes("Inter") && f.status === "loaded"
      ),
    }))
  ).toMatchObject({ size: "14px", inter: true });
  await implement.click();
  await page.getByRole("button", { name: "Undo" }).click();
  expect(await page.evaluate(() => window.calls.slice(-2))).toEqual([
    { command: "implement_agent_plan", id: "turn" },
    { command: "undo_agent_turn", id: "turn" },
  ]);
});

test("narrow sidebar keeps short bubbles on one line and renders fenced code", async ({
  page,
  context, browserName,
}) => {
  await page.setViewportSize({ width: 361, height: 620 });
  if(browserName==="webkit") {
    // Playwright WebKit cannot grant desktop clipboard permissions.
    await page.addInitScript(()=>{let contents="";Object.defineProperty(navigator,"clipboard",{value:{
      writeText:async value=>{contents=value},readText:async()=>contents
    }});});
  } else await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.addInitScript(() => {
    window.ipc = {
      postMessage: () =>
        window.agentState({
          history: {
            turns: [
              {
                id: "t",
                status: "complete",
                text: "try again",
                answer:
                  "The **first four bars** are 241–244.\n\n```text\nstart 241\nend 245\n```",
                activity: [],
                affected: [],
                refs: { selected: [], tracks: {} },
              },
            ],
          },
          tracks: ["A1 Kick"],
        }),
    };
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  const block = page.locator('[data-slot="code-block"]');
  await expect(block.locator('[data-slot="code-block-line"]')).toHaveCount(2);
  // A stale clipboard must not let a broken Copy button pass.
  await page.evaluate(() => navigator.clipboard.writeText("before copying the code block"));
  await block.getByRole("button", { name: "Copy" }).click();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  // Windows can return CRLF. Preserve all other whitespace and line boundaries.
  expect(copied.replaceAll("\r\n", "\n")).toBe("start 241\nend 245");
  expect(
    await page.getByText("try again", { exact: true }).evaluate(el => {
      const r = document.createRange();
      r.selectNodeContents(el);
      return r.getClientRects().length;
    })
  ).toBe(1);
  const plus = page.getByRole("button", { name: "Insert reference" });
  await expect(plus.locator("svg")).toBeVisible();
  await plus.click();
  await page.getByRole("menuitem", { name: "@cycle" }).click();
  await expect(
    page.getByRole("textbox", { name: "Message", exact: true })
  ).toHaveValue("@cycle ");
  await page.screenshot({ path: test.info().outputPath("sidebar.png") });
});

test("choose a library subfolder with spaces and keep a request-scoped mention", async ({page}) => {
  await page.addInitScript(()=>{
    window.calls=[];
    window.ipc={postMessage(raw){
      const cmd=JSON.parse(raw);window.calls.push(cmd);
      if(cmd.command==="search_agent_library_folders"){
        const label=cmd.query.endsWith("/")?"My Pack/Kick Drums":"My Pack";
        queueMicrotask(()=>window.agentFolders(cmd.query,[{label,library:"stable-id",path:cmd.query.endsWith("/")?"Kick Drums":""}]));
      }
    }};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  const input=page.getByRole("textbox",{name:"Message",exact:true});
  await input.fill('@library:"My Pack/');
  await expect(page.getByRole("option").first()).toContainText("Kick Drums");
  await input.press("Tab");
  await expect(input).toHaveValue('@library:"My Pack/Kick Drums" ');
  await input.press("Enter");
  expect(await page.evaluate(()=>window.calls.find(c=>c.command==="send_agent_message").text)).toContain('@library:"My Pack/Kick Drums"');
  expect(await page.evaluate(()=>window.calls.some(c=>c.command.includes("set_pool")))).toBe(false);
});

test("arrangement plan list fits a narrow sidebar with its details visible", async ({page}) => {
  await page.setViewportSize({width: 320, height: 800});
  await page.addInitScript(() => {
    window.ipc = {postMessage(raw) {
      if (JSON.parse(raw).command === "get_agent_chat") window.agentState({history: {turns: [{
        id: "plan-list", text: "Plan an arrangement", provider: "codex", plan: true, status: "complete",
        answer: "172 BPM\n\n- **Intro** · Bars 1–32 · 0:00–0:45. Bring the kick in late.\n- **First drop** · Bars 33–96. Bring in the two-step drums and leave room for the snare.",
        activity: [], affected: [], refs: {selected: [], tracks: {}},
      }]}});
    }};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  const sections = page.getByRole("log").getByRole("listitem");
  await expect(sections).toHaveCount(2);
  await expect(sections.last()).toContainText("leave room for the snare");
  expect(await sections.evaluateAll(items => items.every(el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= innerWidth))).toBe(true);
});

test("a discarded draft shows its error and Resume only continues pending messages", async ({page})=>{
  await page.setViewportSize({width:320,height:620});
  await page.addInitScript(()=>{
    window.calls=[];
    window.ipc={postMessage(raw){window.calls.push(JSON.parse(raw).command)}};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  await page.evaluate(()=>{
    window.failedTurn={id:"1",status:"failed",text:"Create sections",provider:"codex",answer:"Implemented 72 tracks.",activity:["Draft discarded."],affected:[],refs:{tracks:{},selected:[]}};
    window.agentState({history:{paused:true,turns:[window.failedTurn]}});
  });
  await expect(page.getByRole("alert")).toContainText("Draft discarded");
  await expect(page.getByText("Implemented 72 tracks.")).toHaveCount(0);
  const resume=page.getByRole("button",{name:"Resume queue"});
  await expect(resume).toHaveCount(0);
  await page.evaluate(()=>window.agentState({history:{paused:true,turns:[window.failedTurn,{...window.failedTurn,id:"2",text:"Use a different Massive sound for each note with cutoff automated so it sounds more interesting",status:"queued"}]}}));
  await expect(resume).toBeVisible();expect((await resume.boundingBox()).width).toBeLessThan(160);
  const toggle = page.getByRole("button",{name:"1 queued"});
  const row = page.locator(".queue li [data-slot=trace-title]");
  const box = await toggle.boundingBox(), button = await resume.boundingBox();
  expect(Math.abs((box.y+box.height/2)-(button.y+button.height/2))).toBeLessThan(2);
  expect(await row.evaluate(el=>el.clientHeight>parseFloat(getComputedStyle(el).lineHeight)*1.5 && el.scrollWidth<=el.clientWidth && el.scrollHeight<=el.clientHeight+1)).toBe(true);
  await resume.click();expect(await page.evaluate(()=>window.calls)).toContain("resume_agent_queue");
});

test("edit text becomes a reply only after the native turn completes", async ({ page }) => {
  await page.addInitScript(() => { window.ipc = { postMessage() {} }; });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(() => typeof window.agentState === "function");
  const update = status => page.evaluate(status => window.agentState({
    history: { turns: [{ id: "draft", text: "Make the beat", status, provider: "codex",
      started_at_ms: Date.now() - 51000, elapsed_ms: status === "complete" ? 134000 : null,
      plan: false, answer: "The beat is ready.", activity: ["place_sample_regions"], affected: [],
      refs: { selected: [], tracks: {} } }] },
  }), status);
  await update("running");
  const trigger = page.getByRole("button", { name: /Working for/ });
  const title = trigger.locator('[data-slot="trace-title"]');
  await expect(trigger).toHaveAccessibleName("Working for 51s");
  await expect(title).toHaveCSS("animation-name", "tw-shimmer");
  await expect.poll(() => title.evaluate(el => el.getAnimations()[0]?.currentTime)).toBeGreaterThan(0);
  await expect(trigger).toHaveAccessibleName("Working for 52s");
  await trigger.click();
  await expect(page.getByText("place_sample_regions")).toBeVisible();
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(title).toHaveCSS("animation-name", "none");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect(page.getByText("The beat is ready.")).toHaveCount(0);
  await update("complete");
  await expect(page.getByText("The beat is ready.")).toBeVisible();
  const done = page.getByRole("button", {name:"Worked for 2m 14s"});
  await expect(done.locator('[data-slot="trace-title"]')).toHaveCSS("animation-name","none");
  await expect(done).toHaveAttribute("aria-expanded","true");
  await done.click();
  await expect(page.getByText("place_sample_regions")).toBeHidden();
  await expect(page.getByText(/Working for/)).toHaveCount(0);
});

test("reply positions seek only on click and leave code literal", async ({page}) => {
  await page.addInitScript(() => {
    window.calls=[];
    window.ipc={postMessage(raw){window.calls.push(JSON.parse(raw));}};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  await page.evaluate(()=>window.agentState({history:{turns:[{id:"r",status:"complete",provider:"codex",text:"Smooth the handoff",answer:"Listen at **bars 200–201** or 4:37.125. **Half-time bridge · bars 204, 208, and 212.** Leave `bar 7` alone. Lower bars 9 and 13, 2 dB.",activity:[],affected:[],refs:{selected:[],tracks:{}}}]}}));
  expect(await page.evaluate(()=>window.calls.filter(x=>x.command==="seek"))).toEqual([]);
  await page.getByRole("button",{name:"bars 200–201"}).click();
  await page.getByRole("button",{name:"4:37.125"}).press("Enter");
  expect(await page.evaluate(()=>window.calls.filter(x=>x.command==="seek"))).toEqual([{command:"seek",bar:200,beat:1},{command:"seek",seconds:277.125}]);
  for(const name of ["bars 204","Bar 208","Bar 212","bars 9","Bar 13"]) await page.getByRole("button",{name,exact:true}).press("Enter");
  expect(await page.evaluate(()=>window.calls.filter(x=>x.command==="seek").slice(2))).toEqual(
    [204,208,212,9,13].map(bar=>({command:"seek",bar,beat:1})));
  await expect(page.getByRole("button",{name:"Bar 2",exact:true})).toHaveCount(0);
  await expect(page.getByRole("button",{name:"bar 7"})).toHaveCount(0);
});

test("completed reply links bar numbers when only the list is bold",async({page})=>{
  await page.addInitScript(()=>{window.calls=[];window.ipc={postMessage:raw=>window.calls.push(JSON.parse(raw))};});
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  await page.evaluate(()=>window.agentState({history:{turns:[{id:"r",status:"complete",provider:"codex",text:"Use the kick",
    answer:"Added {{ref:t16s56}} on the last sixteenth of bars **204, 208, and 212**. Each hit is 2 dB quieter than the original and has a 25 ms fade.",
    citations:{t16s56:{label:"TT01_Analogue Sine Kick.wav"}},activity:[],affected:[],refs:{selected:[],tracks:{}}}]}}));
  const reply=page.getByRole("log");
  await expect(reply.getByRole("button",{name:"TT01_Analogue Sine Kick.wav"})).toBeVisible();
  for(const bar of [204,208,212]) await reply.locator("strong button").filter({hasText:String(bar)}).click();
  expect(await page.evaluate(()=>window.calls.filter(c=>c.command==="seek"))).toEqual([204,208,212].map(bar=>({command:"seek",bar,beat:1})));
});

test("sample chips resolve tool identity, pin details and never audition on open",async({page})=>{
  await page.addInitScript(()=>{
    window.calls=[];
    window.ipc={postMessage(raw){
      const c=JSON.parse(raw);window.calls.push(c);
      if(c.action==="details") queueMicrotask(()=>window.dispatchEvent(new CustomEvent("citation-detail",{detail:[[c.turn,c.token],{library_name:"Pack Two",path:"Very long sample library folder name for tooltip coverage/Kick.wav",metadata:{audio_file_properties:{sample_rate_hz:44100,channels:2}},can_audition:true,library_available:true,project_path:"Samples/Kick.wav",duration_seconds:.125}]})));
    }};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  const a="1".repeat(32),b="t9s2";
  await page.evaluate(([a,b])=>window.agentState({history:{turns:[{id:"t",status:"complete",provider:"codex",text:"Compare kicks",answer:"Use {{ref:"+a+"}} or `{{ref:"+b+"}}`. Unknown.wav is plain text. {{ref:16be12b07604a13b1e9c70ba10f20}}",activity:[],affected:[],citations:{[a]:{label:"Kick.wav"},[b]:{label:"Kick.wav"}},refs:{selected:[],tracks:{}}}]}}),[a,b]);
  const chips=page.getByRole("button",{name:"Kick.wav",exact:true});await expect(chips).toHaveCount(2);
  await chips.nth(1).hover();await expect(page.getByText("Pack Two / Very long sample library folder name for tooltip coverage")).toBeVisible();
  await chips.nth(1).click();await page.mouse.move(0,0);
  await expect(page.getByText("0.125 s · 44.1 kHz · Stereo")).toBeVisible();
  await expect(page.getByText("Sample unavailable")).toBeVisible();
  const path=page.getByText("Pack Two / Very long sample library folder name for tooltip coverage",{exact:true});
  expect(await path.evaluate(el=>el.scrollWidth>el.clientWidth)).toBe(true);
  await path.hover();await expect(page.locator('[data-slot="tooltip-content"]')).toHaveText("Pack Two / Very long sample library folder name for tooltip coverage");
  expect(await page.evaluate(()=>window.calls.filter(x=>x.action&&x.action!=="details"))).toHaveLength(0);
  await page.getByRole("button",{name:"Audition sample"}).click();
  await page.getByRole("button",{name:"Used in Project"}).click();
  expect(await page.evaluate(()=>window.calls.filter(x=>["project","audition"].includes(x.action)).map(x=>[x.token,x.action]))).toEqual([[b,"audition"],[b,"project"]]);
  await expect(page.getByRole("button",{name:"Unknown.wav"})).toHaveCount(0);
});

test("changed regions disclose ten at a time and locate the selected hit", async({page})=>{
  await page.addInitScript(()=>{
    window.calls=[];window.rows=Array.from({length:23},(_,i)=>({id:"kick"+i,available:i!==22,track:"Kick 2",sample:"Kick.wav",start_seconds:284.564+i,group:i<3?"Added":"Muted"}));
    window.ipc={postMessage(raw){const c=JSON.parse(raw);window.calls.push(c);if(c.command==="list_agent_turn_regions")queueMicrotask(()=>window.dispatchEvent(new CustomEvent("turn-regions",{detail:[c.turn,{rows:window.rows}]})))}};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  await page.evaluate(()=>window.agentState({history:{turns:[{id:"k",status:"complete",provider:"codex",text:"edit kicks",answer:"Done",affected:window.rows.map(r=>r.id),activity:[],refs:{selected:[],tracks:{}}}]}}));
  const trigger=page.getByRole("button",{name:"Changed 23 regions"});
  await expect(trigger).toHaveAttribute("aria-expanded","false");await trigger.press("Enter");
  const hits=page.getByRole("link",{name:/Kick 2 · Kick.wav/});
  await expect(hits).toHaveCount(10);await expect(page.getByText("Added · 3")).toBeVisible();
  await expect(page.getByText("Muted · 20")).toBeVisible();await hits.first().press("Enter");
  expect(await page.evaluate(()=>window.calls.filter(c=>c.command==="reveal_region"))).toEqual([{command:"reveal_region",id:"kick0",locate:true}]);
  await page.getByRole("button",{name:"Show 10 more"}).click();await expect(hits).toHaveCount(20);
  await page.getByRole("button",{name:"Show 3 more"}).click();await expect(page.getByText("Region unavailable")).toBeVisible();
  await trigger.click();await trigger.click();await expect(hits).toHaveCount(10);
});

test("Targets only lists captured inputs, independently of changed regions",async({page})=>{
  await page.addInitScript(()=>{window.ipc={postMessage(){}};});
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  const update=refs=>page.evaluate(refs=>window.agentState({history:{turns:[{id:"k",status:"complete",provider:"codex",text:"Implement this plan @",answer:"Done",affected:["r"],activity:[],refs}]}}),refs);
  const targets=page.getByRole("button",{name:"Targets",exact:true});
  await update({selected:[],tracks:{}});await expect(targets).toHaveCount(0);
  await expect(page.getByRole("button",{name:"Changed 1 region"})).toBeVisible();
  await update({selected:[],tracks:{"@a1":"kick"},cycle:{start_seconds:1,end_seconds:2},libraries:{Drums:{}}});
  await targets.click();await expect(page.getByText("@a1 · kick")).toBeVisible();
  await expect(page.getByText("0 selected regions")).toHaveCount(0);
  await expect(page.getByText("Library · Drums")).toBeVisible();await expect(page.getByText("Cycle · 1–2 s")).toBeVisible();
  await update({selected:["r"],tracks:{}});await expect(page.getByText("1 selected region")).toBeVisible();
});

test("region-list reply expands original edit in Plan without an Implement action",async({page})=>{
  await page.addInitScript(()=>{window.calls=[];window.ipc={postMessage:s=>{const c=JSON.parse(s);window.calls.push(c);if(c.command==="list_agent_turn_regions")queueMicrotask(()=>window.dispatchEvent(new CustomEvent("turn-regions",{detail:[c.turn,{rows:[{id:"kick",track:"Kick 2",sample:"Sine Kick.wav",available:true,group:"Changed",start_seconds:284.564}]}]})))}}});
  await page.goto(pathToFileURL(resolve("bundle.html")).href);await page.waitForFunction(()=>typeof window.agentState==="function");
  await page.evaluate(()=>{const base={status:"complete",refs:{},activity:[],provider:"codex"};
    window.agentState({history:{turns:[{...base,id:"edit",text:"add kick",answer:"Added",affected:["kick"]},{...base,id:"show",text:"show the changed regions",plan:true,region_list_from:"edit",affected:[],answer:"Showing one region."}]}})});
  const replies=page.getByRole("article");
  await expect(replies.first().getByRole("button",{name:"Changed 1 region"})).toHaveAttribute("aria-expanded","false");
  await expect(replies.last().getByRole("button",{name:"Changed 1 region"})).toHaveAttribute("aria-expanded","true");
  await expect(replies.last().getByRole("button",{name:"Implement"})).toHaveCount(0);
  await expect(replies.last().getByText("Changed · 1")).toHaveCount(0);
  const row=replies.last().getByRole("link",{name:/Sine Kick.wav/});
  await expect(row.locator(':scope > [data-slot="trace-line"] > [data-slot="trace-title"] + [data-slot="trace-icon"] svg')).toHaveCount(1);
  await row.click();
  expect(await page.evaluate(()=>window.calls.filter(c=>c.command==="list_agent_turn_regions"||c.command==="reveal_region"))).toEqual([{command:"list_agent_turn_regions",turn:"edit"},{command:"reveal_region",id:"kick",locate:true}]);
});

test("sample-name search opens a paged group and reveals the exact placement",async({page})=>{
  await page.addInitScript(()=>{
    window.calls=[];
    window.ipc={postMessage(raw){
      const cmd=JSON.parse(raw);window.calls.push(cmd);
      if(cmd.command==="search_regions_by_sample_name"){
        const {query,asset_id,offset}=cmd;
        const rows=asset_id?Array.from({length:Math.min(10,12-offset)},(_,i)=>({asset_id,id:"hit-"+(offset+i),track:"A1 Kick",start_seconds:offset+i})): [];
        queueMicrotask(()=>window.dispatchEvent(new CustomEvent("region-search",{detail:[[query,asset_id,offset],{total:12,muted:1,unmuted:11,groups:[{asset_id:"k",name:"Kick.wav",count:12}],rows}]})));
      }
    }};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.evaluate(()=>window.agentState({history:{turns:[{id:"find",provider:"codex",text:"find kick",answer:"Found kicks.",status:"complete",refs:{},affected:[],activity:[],region_search:"kick"}]}}));
  await page.getByRole("button",{name:"Kick.wav · 12"}).click();
  await expect(page.locator('a[href^="#region-"]')).toHaveCount(10);
  await page.getByRole("button",{name:"Next 10"}).click();
  await expect(page.locator('a[href^="#region-"]')).toHaveCount(2);
  await page.locator('a[href="#region-hit-10"]').click();
  expect(await page.evaluate(()=>window.calls.at(-1))).toMatchObject({command:"reveal_region",id:"hit-10",locate:true});
});

test("transcript drag selection and composer text shortcuts",async({page})=>{
  await page.addInitScript(()=>window.ipc={postMessage(){}});
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  await page.evaluate(()=>window.agentState({history:{turns:[{id:"copy",provider:"codex",text:"Clipboard test",answer:"Drag these words to copy them.",status:"complete",refs:{},affected:[],activity:[]}]}}));
  const reply=page.getByText("Drag these words to copy them.",{exact:true});
  await page.evaluate(()=>document.fonts.ready);
  const box=await reply.evaluate(el=>{
    const range=document.createRange(); range.setStart(el.firstChild,0); range.setEnd(el.firstChild,16);
    const {left,right,y,height}=range.getBoundingClientRect(); return {left,right,y:y+height/2};
  });
  await page.mouse.move(box.left+0.5,box.y); await page.mouse.down();
  await page.mouse.move(box.right,box.y,{steps:15}); await page.mouse.up();
  expect(await page.evaluate(()=>window.getSelection().toString())).toBe("Drag these words");
  const primary=process.platform==="darwin"?"Meta":"Control";
  await page.keyboard.press(primary+"+c");
  const input=page.getByRole("textbox",{name:"Message",exact:true});
  await input.fill("replace this draft"); await input.press(primary+"+a"); await input.press(primary+"+v");
  await expect(input).toHaveValue("Drag these words");
  await input.press(primary+"+a"); await input.press(primary+"+x"); await expect(input).toHaveValue("");
  await input.press(primary+"+v"); await expect(input).toHaveValue("Drag these words");
});

test("reply and code copy buttons paste their exact text without the async clipboard API",async({page})=>{
  await page.addInitScript(()=>{
    window.ipc={postMessage(){}};
    Object.defineProperty(navigator,"clipboard",{value:undefined});
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.waitForFunction(()=>typeof window.agentState==="function");
  const code="kick(1)\nsnare(2)";
  const answer="Beat 🥁\n\n```js\n"+code+"\n```";
  await page.evaluate(answer=>window.agentState({history:{turns:[{id:"copy",provider:"codex",text:"Test",answer,status:"complete",refs:{},affected:[],activity:[]}]}}),answer);
  const input=page.getByRole("textbox",{name:"Message",exact:true});
  for (const [button,expected] of [["Copy reply",answer],["Copy",code]]) {
    await page.getByRole("button",{name:button,exact:true}).click();
    await input.fill("");
    await input.press(process.platform==="darwin"?"Meta+v":"Control+v");
    await expect(input).toHaveValue(expected);
  }
});

test("each Show in Sample Editor button opens its own retained render without auditioning", async ({page})=>{
  await page.addInitScript(()=>{
    window.calls=[];
    window.ipc={postMessage:raw=>window.calls.push(JSON.parse(raw))};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  await page.evaluate(()=>window.agentState({audio_previews:{a:"Absynth 6",b:"Absynth 6"},history:{turns:[{id:"turn",status:"complete",provider:"codex",text:"Render",answer:"Ready",audio_previews:["a","b","expired"],activity:[],affected:[],refs:{}}]}}));
  const buttons=page.getByRole("button",{name:"Show in Sample Editor"});
  await expect(buttons).toHaveCount(2);
  await buttons.nth(0).click();
  await buttons.nth(1).click();
  expect(await page.evaluate(()=>window.calls.filter(x=>x.command!=="get_agent_chat"))).toEqual([
    {command:"show_audio_processing_result",id:"a"},{command:"show_audio_processing_result",id:"b"}]);
});

test("recorded activity is lazy, paginated, and preserves sample and region identity",async({page})=>{
  await page.setViewportSize({width:300,height:720});
  await page.addInitScript(()=>{
    window.calls=[];
    window.ipc={postMessage(raw){
      const c=JSON.parse(raw);window.calls.push(c);
      if(c.command==="get_agent_chat") window.agentState({history:{turns:[{
        id:"activity",text:"loops",provider:"codex",status:"complete",answer:"Done.",
        recorded:true,committed:true,activity:["get_library_sample_metadata"],elapsed_ms:9000,
        refs:{tracks:{},selected:[]},affected:[]
      }]}});
      if(c.command==="get_agent_activity"){
        const data=c.group===null?{total:1,groups:[{tool:"get_library_sample_metadata",group:0,items:161}],rows:[]}:
          {total:161,groups:[],rows:c.offset?[{tool:"place_sample_regions",region_id:"exact",region_available:true,track_name:"Bass",start:4,unit:"s",args:{},result:"exact"}]:[
            {tool:"get_library_sample_metadata",token:"act0_0",reference:{label:"Loop 07.wav"},args:{},result:{audio_file_properties:{duration_seconds:8}},ms:3}
          ]};
        queueMicrotask(()=>window.dispatchEvent(new CustomEvent("agent-activity",{detail:[[c.turn_id,c.group,c.offset],data]})));
      }
      if(c.command==="agent_media_citation" && c.action==="details")
        queueMicrotask(()=>window.dispatchEvent(new CustomEvent("citation-detail",{detail:[[c.turn,c.token],{can_audition:true,library_available:true}]})));
    }};
  });
  await page.goto(pathToFileURL(resolve("bundle.html")).href);
  const worked=page.getByRole("button",{name:"Worked for 9s"});
  await expect(worked).toBeVisible();
  expect(await page.evaluate(()=>window.calls.some(c=>c.command==="get_agent_activity"))).toBeFalsy();
  await worked.click();
  await page.getByText("Inspected sample metadata · 161").click();
  await page.getByText("View JSON · 3 ms").click();
  await expect(page.locator("pre")).toContainText("duration_seconds");
  await page.getByText("Loop 07.wav").click();
  await page.getByRole("button",{name:"Audition sample"}).click();
  await page.keyboard.press("Escape");
  await page.getByText("Next 10").click();
  await page.getByText("Bass · 4 s").click();
  const calls=await page.evaluate(()=>window.calls);
  expect(calls).toContainEqual({command:"agent_media_citation",turn:"activity",token:"act0_0",action:"audition"});
  expect(calls).toContainEqual({command:"reveal_region",id:"exact",locate:true});
});

for (const width of [260, 420]) {
  test("prompt suggestions fill a draft without submitting at " + width + "px", async ({ page }) => {
    await page.setViewportSize({ width, height: 460 });
    await page.addInitScript(() => {
      window.calls = [];
      window.ipc = { postMessage: raw => window.calls.push(JSON.parse(raw)) };
    });
    await page.goto(pathToFileURL(resolve("bundle.html")).href);
    const message = page.getByRole("textbox", { name: "Message", exact: true });
    const suggestions = page.getByRole("group", { name: "Prompt suggestions" });
    await expect(suggestions.getByRole("button")).toHaveCount(2);
    await suggestions.getByRole("button", { name: "Write a song" }).click();
    await expect(message).toBeFocused();
    const original = await message.inputValue();
    expect(original).toMatch(/^Make me a 6 minute moody house song with 48 tracks\..*developed forms\.$/);
    await expect(suggestions).toHaveCount(0);
    await message.fill("");
    await page.evaluate(() => window.agentState({
      history: { turns: [], composer: { provider: "codex", model: "test", plan: true } },
      tracks: ["A1 Bass"],
    }));
    await suggestions.getByRole("button", { name: "Develop a groove" }).press("Enter");
    await expect(message).toBeFocused();
    expect(await message.inputValue()).toContain(original + " Treat the supplied 16-bar groove");
    await message.fill("My variation");
    await expect(suggestions).toHaveCount(0);
    expect(await page.evaluate(() => window.calls.map(c => c.command))).toEqual(["get_agent_chat"]);
    await message.press("Enter");
    expect(await page.evaluate(() => window.calls.at(-1))).toMatchObject({
      command: "send_agent_message", text: "My variation", plan: true, model: "test",
    });
    await page.evaluate(() => window.agentSubmitted(true));
    await expect(suggestions).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  });
}

for (const width of [260, 420, 560]) {
  test("composer selects speed, effort and Claude at " + width + "px", async ({ page }) => {
    await page.setViewportSize({ width, height: 600 });
    await page.addInitScript(() => {
      window.calls = [];
      const composer = { provider: "codex", model: "", plan: true };
      const models = [
        { provider: "codex", id: "sol", label: "GPT-6.2-Sol", efforts: ["low", "high"], speeds: ["fast", "ultrafast"] },
        { provider: "claude", id: "sonnet", label: "Claude Sonnet", efforts: ["medium", "high"], speeds: [] },
      ];
      window.ipc = { postMessage(raw) {
        const cmd = JSON.parse(raw);
        window.calls.push(cmd);
        if (cmd.command === "set_agent_composer") {
          Object.assign(composer, { provider: cmd.provider, model: cmd.model,
            effort: cmd.effort === "default" ? null : cmd.effort,
            speed: cmd.speed === "standard" ? null : cmd.speed });
        }
        queueMicrotask(() => window.agentState({ models, history: { composer: { ...composer }, turns: [] } }));
      }};
    });
    await page.goto(pathToFileURL(resolve("bundle.html")).href);
    const button = name => page.getByRole("button", { name });
    const choose = async (name, value) => {
      await button(name).click();
      await page.getByRole("menuitemradio", { name: value, exact: true }).click();
    };
    const message = page.getByRole("textbox", { name: "Message", exact: true });
    await message.fill("keep my draft");
    await choose(/Provider and model/, "GPT-6.2-Sol");
    await choose(/Reasoning effort/, "Low");
    await choose(/Speed/, "Ultrafast");
    await expect(message).toHaveValue("keep my draft");
    await expect(button(/Speed, Ultrafast/)).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await button(/^Send$/).click();
    expect(await page.evaluate(() => window.calls.find(c => c.command === "send_agent_message")))
      .toMatchObject({ provider: "codex", model: "sol", plan: true, effort: "low", speed: "ultrafast" });
    await choose(/Provider and model/, "Claude Sonnet");
    await expect(button(/Speed/)).toHaveCount(0);
    await expect(button(/Reasoning effort, Default/)).toBeVisible();
    await choose(/Reasoning effort/, "High");
    expect(await page.evaluate(() => window.calls.at(-1)))
      .toMatchObject({ provider: "claude", model: "sonnet", effort: "high", speed: "standard" });
    await button(/Provider and model/).click();
    await page.getByRole("menuitem", { name: /Custom Claude/ }).click();
    const custom = page.getByRole("textbox", { name: "Custom model ID" });
    await custom.fill("claude-custom");
    await custom.press("Enter");
    await expect(button(/Provider and model, claude-custom/)).toBeVisible();
  });
}
