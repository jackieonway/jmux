import { run } from "./server.mjs";
import assert from "node:assert/strict";
await run(async ({ browser, base, state }) => {
  const p = await browser.newPage({ locale: "zh-CN" });
  p.setDefaultTimeout(3500);
  await p.goto(base + "/#/settings");
  await p.getByText(/在 Chrome 或支持安装的浏览器打开/).waitFor();
  await p.evaluate(() => {
    const e = new Event("beforeinstallprompt", { cancelable: true });
    e.prompt = () => window.promptCount++;
    window.promptCount = 0;
    window.dispatchEvent(e);
  });
  const install = p.getByRole("button", { name: "安装应用", exact: true });
  await install.waitFor();
  assert.equal(await p.evaluate(() => window.promptCount), 0);
  await p.context().setOffline(true);
  await p.getByText(/离线/).waitFor();
  assert(await install.isDisabled());
  await p.context().setOffline(false);
  await install.click();
  assert.equal(await p.evaluate(() => window.promptCount), 1);
  await p.evaluate(() => window.dispatchEvent(new Event("appinstalled")));
  await p.getByText(/已安装/).waitFor();
  assert.equal(await install.count(), 0);
  assert.deepEqual(state.writes, []);
  console.log("合成安装事件、浏览器引导、离线禁用、主动安装及已安装展示通过");
});
