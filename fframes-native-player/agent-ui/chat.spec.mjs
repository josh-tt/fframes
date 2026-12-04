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
      await message.fill("inspect @A");
      await message.press("Tab");
      await expect(message).toHaveValue("inspect @A1 ");
      await message.press("Enter");
      await expect(
        page.getByRole("button", { name: "Stop", exact: true })
      ).toBeVisible();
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
        page.getByRole("combobox", { name: "Provider", exact: true })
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
  await page.getByRole("button", { name: "Implement" }).click();
  await page.getByRole("button", { name: "Undo" }).click();
  expect(await page.evaluate(() => window.calls.slice(-2))).toEqual([
    { command: "implement_agent_plan", id: "turn" },
    { command: "undo_agent_turn", id: "turn" },
  ]);
});
