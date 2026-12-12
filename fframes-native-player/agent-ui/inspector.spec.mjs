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

test("disclosures preserve exact edits, property indices and selection preferences", async ({
  page,
}) => {
  const state = {
    ...fixture,
    region: {
      ...fixture.region,
      count: 1,
      source: "Loop 135 Bpm Eliot.wav",
      rows: [
        ...fixture.region.rows,
        { label: "Duration s", value: "1.3953488372093021", action: "input" },
        { label: "Playback", value: "Repitch", action: "button" },
        { label: "Follow Tempo", value: "On", action: "button" },
        { label: "Add effect", value: "", action: null },
        { label: "Stereo width", value: "+", action: "button" },
      ],
    },
  };
  await page.evaluate(s => window.inspectorUpdate(s), state);
  const button = name => page.getByRole("button", { name, exact: true });
  await expect(button("Region")).toContainText(state.region.source);
  await expect(button("Duration s")).toBeHidden();
  await button("Placement").press("Enter");
  await expect(button("Duration s")).toHaveText("1.395");
  await button("Duration s").click();
  const input = page.getByRole("textbox", { name: "Duration s" });
  await expect(input).toHaveValue("1.3953488372093021");
  await input.fill("2.375");
  await input.press("Enter");
  await button("Playback").click();
  await page.getByRole("switch", { name: "Follow Tempo" }).click();
  await button("Add effect").click();
  await button("Stereo width").click();
  expect(
    await page.evaluate(() =>
      window.events
        .filter(e => e.op === "property")
        .map(e => [e.index, e.label, e.value])
    )
  ).toEqual([
    [3, "Duration s", "2.375"],
    [5, "Follow Tempo", ""],
    [7, "Stereo width", ""],
  ]);
  await button("Region").click();
  await expect
    .poll(() =>
      page.evaluate(
        () => window.events.filter(e => e.op === "geometry").at(-1)?.bounds
      )
    )
    .not.toHaveProperty("p3");
  await page.evaluate(
    s => window.inspectorUpdate({ ...s, target: "other" }),
    state
  );
  await expect(button("Region")).toHaveAttribute("aria-expanded", "false");
  await button("Region").click();
  await expect(button("Duration s")).toBeVisible();
});

test("long names and both gain buttons fit the inspector at every width", async ({
  page,
}) => {
  const long = "Loop".repeat(150);
  await page.evaluate(s => window.inspectorUpdate(s), {
    ...fixture,
    track: { ...fixture.track, name: long, pool: long },
    region: { ...fixture.region, source: long, count: 1 },
  });
  for (const width of [152, 220, 392]) {
    await page.setViewportSize({ width, height: 800 });
    for (const name of ["Increase region gain", "Decrease region gain"]) {
      const button = page.getByRole("button", { name });
      await expect(button).toBeInViewport({ ratio: 1 });
      await button.click();
    }
    expect(
      await page
        .locator(".regions")
        .evaluate(el => el.scrollWidth <= el.clientWidth)
    ).toBe(true);
  }
  expect(
    await page.evaluate(() =>
      window.events.filter(e => e.op === "nudge").map(e => e.value)
    )
  ).toEqual(["1", "-1", "1", "-1", "1", "-1"]);
});

test("Region Effects stays independent and adding an effect keeps the picker in place", async ({
  page,
}) => {
  await page.setViewportSize({ width: 260, height: 320 });
  const state = {
    ...fixture,
    scroll: 0,
    region: {
      ...fixture.region,
      count: 1,
      source: "Kick.wav",
      rows: [
        ...fixture.region.rows,
        { label: "Duration s", action: "input", value: "1" },
        { label: "Add effect", action: null, value: "" },
        ...[
          "Stereo width",
          "High-pass",
          "Low-pass",
          "Compressor",
          "Normalize",
        ].map(label => ({ label, value: "+", action: "button" })),
      ],
    },
  };
  await page.evaluate(s => window.inspectorUpdate(s), state);
  const button = name => page.getByRole("button", { name, exact: true });
  const region = page
    .locator('[data-slot="card"]')
    .filter({ has: button("Region") });
  await expect(region.getByRole("button").last()).toHaveText("Sample Editor");
  await expect(button("Region Effects")).toContainText("None");
  await button("Region").click();
  await expect(button("Add effect")).toBeVisible();
  await button("Region Effects").click();
  await expect(button("Add effect")).toBeHidden();
  await button("Region").click();
  await button("Region Effects").click();
  await button("Add effect").click();
  const picker = button("Compressor");
  await picker.click();
  state.scroll = await page.locator(".regions").evaluate(el => el.scrollTop);
  expect(state.scroll).toBeGreaterThan(0);
  const before = await picker.boundingBox();
  state.region.rows.splice(
    4,
    0,
    { label: "1. Compressor", action: null, value: "" },
    { label: "Ratio", action: "input", value: "3" }
  );
  await page.evaluate(s => window.inspectorUpdate(s), state);
  await expect(button("1. Compressor")).toBeVisible();
  await expect(button("Region Effects")).not.toContainText("None");
  await expect(picker).toBeFocused();
  expect((await picker.boundingBox()).y).toBeCloseTo(before.y, 0);
  await picker.click();
  expect(
    await page.evaluate(() =>
      window.events.filter(e => e.op === "property").map(e => e.index)
    )
  ).toEqual([8, 10]);
});

test("collapsed Fades shows the active edges, curve and exact times", async ({
  page,
}) => {
  await page.setViewportSize({ width: 220, height: 720 });
  const fades = page.getByRole("button", { name: "Fades", exact: true });
  const line = fades.locator("polyline");
  async function update(start, end, curve = "EqualPower") {
    await page.evaluate(s => window.inspectorUpdate(s), {
      ...fixture,
      region: {
        ...fixture.region,
        rows: [
          { label: "Fade in s", value: start, action: "input" },
          { label: "Fade out s", value: end, action: "input" },
          { label: "Fade curve", value: curve, action: "button" },
        ],
      },
    });
  }
  await update("0", "0");
  await expect(fades).toBeVisible();
  await expect(line).toHaveCount(0);
  await update("1", "0");
  await expect(line).toHaveAttribute("points", /^0,14\.00 .*64,2\.00$/);
  await update("0", "0.006");
  await expect(line).toHaveAttribute("points", /^0,2\.00 .*64,14\.00$/);
  const curves = new Set();
  for (const [index, curve] of [
    "Linear",
    "EqualPower",
    "SCurve",
    "Exponential",
  ].entries()) {
    await update("1", "0.006", curve);
    await expect(fades).toHaveAccessibleDescription(
      "Fade in 1 s, Fade out 0.006 s"
    );
    await expect(line).toHaveAttribute(
      "points",
      /^0,14\.00 .*32,2\.00 .*64,14\.00$/
    );
    await expect
      .poll(async () => {
        curves.add(await line.getAttribute("points"));
        return curves.size;
      })
      .toBe(index + 1);
  }
  await fades.click();
  await expect(line).toHaveCount(0);
  await fades.click();
  await expect(line).toBeVisible();
  await update("Mixed", "0");
  await expect(fades).toContainText("Mixed");
  await expect(line).toHaveCount(0);
});
