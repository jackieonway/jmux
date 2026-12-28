import assert from "node:assert/strict";
import { run } from "./server.mjs";

let writable = false;
await run(async ({ browser, base }) => {
  const page = await browser.newPage({
    locale: "zh-CN",
    serviceWorkers: "block",
    viewport: { width: 390, height: 844 },
  });
  page.setDefaultTimeout(6000);
  // 仅在浏览器内模拟 HTTPS 入口，所有 HTTP 请求仍由回环夹具处理。
  const origin = "https://jmux.test";
  await page.route(origin + "/**", async route => {
    const url = route.request().url().replace(origin, base);
    await route.fulfill({ response: await route.fetch({ url }) });
  });
  let monitor;
  await page.routeWebSocket("**/ws", ws => {
    monitor = ws;
    ws.send(JSON.stringify({ type: "server_hello", bootId: "same", protocolVersion: 2 }));
  });
  await page.goto(origin + "/#/codex");
  const create = page.getByRole("button", { name: "新建 Codex 任务" });
  await page.getByRole("button", { name: "打开终端", exact: true }).first().waitFor();
  assert.equal(await create.count(), 0);
  await page.evaluate(() => window.beforeUpdate = true);
  const change = JSON.stringify({ type: "jmux_event", event: { type: "capabilities_changed" } });
  writable = true;
  monitor.send(change);
  await create.waitFor();
  writable = false;
  monitor.send(change);
  await create.waitFor({ state: "detached" });
  writable = true;
  await monitor.close();
  await create.waitFor();
  assert.equal(await page.evaluate(() => window.beforeUpdate), true);
  assert.equal(new URL(page.url()).hash, "#/codex");
  console.log("手机权限事件、同一启动标识断线重连与页面保留通过");
}, (path, req, res, state) => {
  if (path.endsWith("/capabilities")) return {
    bootId: "same", platform: "windows", protocolVersion: 2, assetRevision: state.revision,
    providers: { codex: { available: true, kinds: ["codex"] } },
    capabilities: { contractVersion: 1, taskRead: true, codexControl: true,
      terminalWrite: writable, taskWrite: writable },
  };
  if (path.startsWith("/api/jmux/codex-tasks")) return { tasks: [] };
  if (path === "/api/providers/dedicated") return { sessions: [] };
});
