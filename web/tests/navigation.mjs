import assert from "node:assert/strict";
import { run } from "./server.mjs";
await run(async ({ browser, base, state }) => {
  const p = await browser.newPage({
    locale: "zh-CN",
    viewport: { width: 390, height: 844 },
  });
  p.setDefaultTimeout(3000);
  const screen = p.locator(".screen:visible");
  const nav = p.locator("nav button");
  await p.goto(base + "/#/list");
  for (const [i, q] of ["alpha", "beta"].entries()) {
    await nav.nth(i).click();
    await screen.locator("input").fill(q);
    await screen
      .locator(".chips button")
      .nth(i + 1)
      .click();
    await screen.evaluate((el) => {
      const pad = document.createElement("div");
      pad.style.height = "1800px";
      el.append(pad);
      el.scrollTop = el.scrollHeight;
    });
    assert(
      await screen.evaluate(
        (el) =>
          el.lastElementChild.getBoundingClientRect().bottom <=
          document.querySelector("nav").getBoundingClientRect().top + 1,
      ),
    );
  }
  await nav.nth(2).click();
  await nav.nth(3).click();
  const count = state.requests.length;
  await p.locator("select").selectOption("dark");
  assert.equal(state.requests.length, count);
  await p.setViewportSize({ width: 844, height: 390 });
  for (const [i, q] of ["alpha", "beta"].entries()) {
    await nav.nth(i).click();
    assert.equal(await screen.locator("input").inputValue(), q);
    assert.equal(
      await screen
        .locator(".chips button")
        .nth(i + 1)
        .getAttribute("aria-pressed"),
      "true",
    );
    assert(await screen.evaluate((el) => el.scrollTop > 500));
  }
  await nav.first().click();
  await p.locator(".list .primary").click();
  await p.locator(".compact button").last().click();
  await p.locator("dialog").waitFor();
  await p.goBack();
  await p.locator("dialog").waitFor({ state: "hidden" });
  await p.locator("[data-route=new]").waitFor();
  await p.locator(".compact button").first().click();
  await p.locator("[data-route=list]").waitFor();
  for (const path of [
    "list",
    "codex",
    "codex/catalog",
    "session/one",
    "codex-task/one",
    "terminal/one",
    "dedicated/one",
    "new",
    "status",
    "settings",
  ]) {
    const tab = path.split("/")[0];
    const page = await browser.newPage();
    page.setDefaultTimeout(3500);
    await page.goto(base + "/#/" + path);
    await page.locator(`[data-route="${tab}"]`).waitFor();
    const primary = ["list", "codex", "settings", "status"].includes(tab);
    assert.equal(await page.locator("nav button").count(), primary ? 4 : 0);
    assert.equal(
      await page.locator("header:visible").evaluate((el) => el.offsetHeight),
      primary || tab === "codex-task" ? 64 : 52,
    );
    if (!primary) {
      await page.locator(".compact button").first().click();
      await page
        .locator(`[data-route=${tab === "codex-task" ? "codex" : "list"}]`)
        .waitFor();
    }
    await page.close();
  }
  console.log("十条深链、旋转、返回、筛选与滚动通过");
});
await run(
  async ({ browser, base }) => {
    const page = await browser.newPage();
    await page.goto(base + "/#/pair");
    await page.locator("header").first().waitFor();
    assert.equal(await page.locator("nav").count(), 0);
  },
  (path) =>
    path === "/api/auth/status" ? { isAuthenticated: false } : undefined,
);
