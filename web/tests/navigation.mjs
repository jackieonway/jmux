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
  await p.getByRole("button", {name:"设置", exact:true}).click();
  await p.setViewportSize({width:320,height:780});
  for (const row of await p.locator(".settings-choice").all()) {
    const [label, control, line] = await row.evaluate(el => [el.firstElementChild.getBoundingClientRect().toJSON(),el.lastElementChild.getBoundingClientRect().toJSON(),el.getBoundingClientRect().toJSON()]);
    assert(control.width >= 108 && control.left >= label.right + 8 && control.right <= line.right + 1);
    assert(Math.abs(label.y + label.height / 2 - (control.y + control.height / 2)) < 2);
  }
  const count = state.requests.length;
  await p.getByLabel("主题", {exact:true}).selectOption("dark");
  assert.equal(state.requests.length, count);
  await p.getByRole("button", {name:"返回", exact:true}).click();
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
  // 此夹具没有终端写权限，禁用入口仍应允许通过深链检查只读新建页。
  assert(await p.locator(".list .primary").isDisabled());
  await p.evaluate(() => { location.hash = "#/new"; });
  await p.locator("[data-route=new]").waitFor();
  assert(await p.getByRole("button", {name:"选择目录"}).isDisabled());
  assert.equal(await p.getByRole("button", {name:"详情"}).count(),0);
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
    "profile",
    "settings",
  ]) {
    const tab = path.split("/")[0];
    const page = await browser.newPage();
    page.setDefaultTimeout(3500);
    await page.goto(base + "/#/" + path);
    await page.locator(`[data-route="${tab}"]`).waitFor();
    const primary = ["list", "codex", "profile", "status"].includes(tab);
    assert.equal(await page.locator("nav button").count(), primary ? 4 : 0);
    assert.equal(
      await page.locator("header:visible").evaluate((el) => el.offsetHeight),
      primary || tab === "codex-task" ? 64 : 52,
    );
    if (!primary) {
      await page.locator(".compact button").first().click();
      await page
        .locator(`[data-route=${tab === "codex-task" ? "codex" : tab === "settings" ? "profile" : "list"}]`)
        .waitFor();
    }
    await page.close();
  }
  console.log("页面深链、旋转、返回、筛选与滚动通过");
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
