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
  const profile = () => page.locator("nav button").last().click();
  await profile();
  await page.getByRole("button", {name:/设备管理.*2 台已绑定设备/}).waitFor();
  await btn("设置").click();
  await btn("启用并测试本机通知").waitFor();
  const ec = require("node:crypto").createECDH("prime256v1");
  const subscription = {endpoint:"https://web.push.apple.com/isolated-fixture",keys:{
    p256dh:ec.generateKeys().toString("base64url"),auth:Buffer.alloc(16,3).toString("base64url")
  }};
  const enrolled = () => page.evaluate(async () => (await (await fetch("/api/settings/notification-preferences")).json()).delivery.registered);
  assert.equal(await enrolled(),false);
  const registered=await page.evaluate(async sub=>{
    const info=await (await fetch("/api/jmux/capabilities")).json();
    const headers={"Content-Type":"application/json","X-JMux-Protocol":String(info.protocolVersion),"X-JMux-Boot":info.bootId,"X-JMux-Assets":info.assetRevision};
    const result=await fetch("/api/settings/push/subscribe",{method:"POST",headers,body:JSON.stringify(sub)});
    return (await result.json()).device?.registered;
  },subscription);
  assert.equal(registered,true);
  assert.equal(await enrolled(),true);
  assert.equal(await other.evaluate(async () => (await (await fetch("/api/settings/notification-preferences")).json()).delivery.registered),false);
  await page.getByLabel("主题", {exact:true}).selectOption("dark");
  await page.getByLabel("语言", {exact:true}).selectOption("en");
  await page.getByRole("heading", {name:"Settings", exact:true}).waitFor();
  assert.equal(reconnects, 0);
  await page.reload();
  await page.getByRole("heading", {name:"Settings", exact:true}).waitFor();
  assert.equal(await page.getByLabel("Theme", {exact:true}).inputValue(), "dark");
  await page.getByLabel("Language", {exact:true}).selectOption("zh");
  await btn("启用采集").click();
  await btn("取消").click();
  await page.locator("dialog").waitFor({ state: "hidden" });
  assert.equal(writes, 0);
  assert(!fs.existsSync(home + "/.claude/settings.json"));
  const stop = page.getByRole("checkbox");
  const initial = await stop.isChecked();
  await stop.click();
  await until(async () => (await stop.isChecked()) !== initial);
  await btn("启用并测试本机通知").waitFor();
  await btn("返回").click();
  await page.getByRole("button", {name:/设备管理/}).click();
  await page
    .getByText(/其他设备/)
    .locator("../..")
    .getByRole("button")
    .click();
  await btn("确认").click();
  await until(() => closed);
  await other.locator("#pair-go").waitFor();
  assert.equal(await other.locator(".frame").count(), 0);
  await until(async () => (await btn("撤销").count()) === 1);
  assert(await page.locator("nav").isVisible());
  await btn("关闭").click();
  await btn("退出登录").click();
  await btn("确认").click();
  await page.locator("#pair-go").waitFor();
  assert.equal(await page.locator(".frame").count(), 0);
  await page.click("#pair-go");
  await profile();
  await until(async () => (await enrolled()) === false);
  await page.getByRole("button", {name:/设备管理/}).click();
  await btn("撤销").click();
  await page
    .locator("dialog")
    .getByText(/本设备/)
    .waitFor();
  await btn("确认").click();
  await page.locator("#pair-code").waitFor();
  assert.equal(await page.locator(".frame").count(), 0);
  console.log(
    "双虚拟设备真实认证、主题语言持久化无重连、拒绝采集、推送设备隔离和退出失效、异端撤销断流、退出再登录与自撤销清屏通过",
  );
};
