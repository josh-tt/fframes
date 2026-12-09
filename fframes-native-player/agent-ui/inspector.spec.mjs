import { test, expect } from "@playwright/test";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
const fixture = {
  target: "selection-A",
  master: -1,
  track: {
    name: "Kick",
    track_level: -2,
    track_pan: 0,
    track_position: 1,
    pool: "Song pool",
  },
  region: {
    id: "r1",
    count: 2,
    source: "Multiple sources",
    gain: null,
    rows: [
      { label: "Placement", value: "", action: null },
      { label: "Pan", value: "Mixed", action: "input" },
      { label: "Mute", value: "Off", action: "button" },
    ],
  },
};
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    window.events = [];
    window.ipc = { postMessage: s => window.events.push(JSON.parse(s)) };
  });
  await page.goto(pathToFileURL(resolve("inspector.html")).href);
  await page.evaluate(s => window.inspectorUpdate(s), fixture);
});
test("mixed values, exact dB, Escape and stale selection drafts", async ({
  page,
}) => {
  const gain = page.getByRole("button", { name: "Gain", exact: true });
  await expect(gain).toHaveText("Mixed");
  await gain.click();
  const field = page.getByRole("textbox", { name: "Gain", exact: true });
  await field.fill("-7.375");
  await field.press("Enter");
  expect(
    await page.evaluate(() => window.events.filter(v => v.op === "gain"))
  ).toEqual([{ op: "gain", target: "selection-A", value: "-7.375" }]);
  await gain.click();
  await field.fill("-8");
  await field.press("Escape");
  await expect(field).toHaveCount(0);
  const pan = page.getByRole("button", { name: "Pan", exact: true });
  await pan.click();
  await page.getByRole("textbox", { name: "Pan", exact: true }).fill("0.25");
  await page.evaluate(
    s => window.inspectorUpdate({ ...s, target: "selection-B" }),
    fixture
  );
  await expect(pan).toHaveText("Mixed");
  expect(
    await page.evaluate(() => window.events.filter(v => v.op === "property"))
  ).toHaveLength(0);
});
test("track drag previews and releases once, and a double click resets", async ({
  page,
}) => {
  const level = page.getByRole("button", { name: "Kick level" });
  const r = await level.boundingBox();
  const x = r.x + r.width / 2,
    y = r.y + r.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 12, { steps: 4 });
  await page.mouse.up();
  expect(
    await page.evaluate(() => window.events.filter(v => v.op === "set"))
  ).toEqual([
    { op: "set", target: "selection-A", kind: "track_level", value: "-5" },
  ]);
  expect(
    await page.evaluate(
      () => window.events.filter(v => v.op === "preview").at(-1).value
    )
  ).toBe("-5");
  await level.dblclick();
  expect(
    await page.evaluate(
      () => window.events.filter(v => v.op === "set").at(-1).value
    )
  ).toBe("0");
});
