import assert from "node:assert/strict";
import { run } from "./server.mjs";

let writable = false;
let control = true;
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
  control = false;
  monitor.send(change);
  await page.getByText("服务离线").waitFor();
  await page.evaluate(() => { location.hash = "#/new"; });
  await page.getByRole("button", { name: "选择目录" }).click();
  const local = page.getByRole("button", { name: "本地", exact: true });
  assert(await local.isDisabled());
  control = true;
  monitor.send(change);
  await local.click();
  await page.getByRole("button", { name: "C:\\", exact: true }).click();
  await page.getByRole("button", { name: "使用此目录" }).click();
  assert.equal(await page.getByRole("button", { name: "选择目录" }).innerText(), "C:\\");
  assert.equal(await page.evaluate(() => window.beforeUpdate), true);
  console.log("手机权限事件、重连与共享服务恢复后原页面选择本地盘符通过");
}, (path, req, res, state) => {
  if (path.endsWith("/capabilities")) return {
    bootId: "same", platform: "windows", protocolVersion: 2, assetRevision: state.revision,
    providers: { codex: { available: true, kinds: ["codex"] } },
    capabilities: { contractVersion: 1, taskRead: true, codexControl: control, remoteCodex: true,
      terminalWrite: writable, taskWrite: writable },
  };
  if (path === "/api/jmux/codex-remote") return { workspaces: [] };
  if (path === "/api/providers/fs/dir-suggestions") return { data: {
    roots: [{ id: "system", path: "C:\\" }], rootId: "system", drives: ["C:\\"],
    home: "C:\\", current: "C:\\", directoryId: "local-id", exact: true, entries: [], suggestions: [],
  }};
  if (path.startsWith("/api/jmux/codex-tasks")) return { tasks: [] };
  if (path === "/api/providers/dedicated") return { sessions: [] };
});
