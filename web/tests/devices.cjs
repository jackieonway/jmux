const assert = require("node:assert/strict"),
  fs = require("node:fs");
module.exports = async ({ page, browser, origin, home, until, pair }) => {
  const other = await browser.newPage({
    locale: "zh-CN",
    ignoreHTTPSErrors: true,
  });
  other.setDefaultTimeout(6000);
  const cdp = await other.context().newCDPSession(other);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  let closed = false,
    opened = false,
    reconnects = 0,
    writes = 0;
  other.on("websocket", (ws) => {
    ws.on("framereceived", () => (opened = true));
    ws.on("close", () => (closed = true));
  });
  page.on("websocket", () => reconnects++);
  page.on("request", (r) => {
    if (r.url().includes("claude-quota") && r.method() === "PUT") writes++;
  });
  await other.goto(origin + "/#/pair?code=" + encodeURIComponent(pair()));
  await other.locator("#pair-code").waitFor();
  await other.click("#pair-go");
  await other.locator("nav").waitFor();
  await until(() => opened);
  const btn = (name) => page.getByRole("button", { name, exact: true });
  const settings = () => page.locator("nav button").last().click();
  await settings();
  await page.getByText(/其他设备/).waitFor();
  await page.getByText(/推送未启用/).waitFor();
  await page.locator("select").selectOption("dark");
  await btn("中文 / EN").click();
  await page.getByText("Sign out").waitFor();
  assert.equal(reconnects, 0);
  await page.reload();
  await page.getByText("Sign out").waitFor();
  assert.equal(await page.locator("select").inputValue(), "dark");
  await btn("中文 / EN").click();
  await btn("启用采集").click();
  await btn("取消").click();
  await page.locator("dialog").waitFor({ state: "hidden" });
  assert.equal(writes, 0);
  assert(!fs.existsSync(home + "/.claude/settings.json"));
  await page.getByRole("checkbox").click();
  await until(() => page.getByRole("checkbox").isChecked());
  await page.getByText(/推送未启用/).waitFor();
  await page
    .getByText(/其他设备/)
    .locator("..")
    .getByRole("button")
    .click();
  await btn("确认").click();
  await until(() => closed);
  await other.locator("#pair-go").waitFor();
  assert.equal(await other.locator(".frame").count(), 0);
  await until(async () => (await btn("撤销").count()) === 1);
  assert(await page.locator("nav").isVisible());
  await btn("退出登录").click();
  await btn("确认").click();
  await page.locator("#pair-go").waitFor();
  assert.equal(await page.locator(".frame").count(), 0);
  await page.click("#pair-go");
  await settings();
  await btn("撤销").click();
  await page
    .locator("dialog")
    .getByText(/本设备/)
    .waitFor();
  await btn("确认").click();
  await page.locator("#pair-code").waitFor();
  assert.equal(await page.locator(".frame").count(), 0);
  console.log(
    "双虚拟设备真实认证、主题语言持久化无重连、拒绝采集、仅保存偏好、异端撤销断流、退出再登录与自撤销清屏通过",
  );
};
