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
 await page.getByRole("tab",{name:"Sample Editor"}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"tab",tab:"editor"});
 await page.evaluate(()=>window.libraryUpdate({tab:"editor",controls:[{key:'ProcessAction("plugin_tail", 0)',label:"Edit tail"}]}));
 await page.getByRole("button",{name:"Edit tail"}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"editor",label:"Edit tail"});
 await page.evaluate(()=>window.libraryUpdate({tab:"editor",controls:[],field:["plugin_tail","Tail","2"]}));
 await page.getByRole("textbox").fill("3");await page.getByRole("button",{name:"Apply"}).click();
 expect(await page.evaluate(()=>window.requests.at(-1))).toMatchObject({op:"field",kind:"plugin_tail",id:"Tail",value:"3"});
});
