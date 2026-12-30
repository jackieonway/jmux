import assert from "node:assert/strict";
import { run } from "./server.mjs";

const id = "workspace-test";
const cwd = "/home/test/example";
const api = "/api/jmux/codex-tasks/" + id;
const view = {
  id, title: "手机端任务", cwd, attachment: "fixture-view", revision: 1,
  status: "idle", activeTurnId: null, lastStoredTurnId: null,
  actions: ["send"], messages: [], prompts: [], interruption: null,
};

await run(async ({ browser, base }) => {
  const page = await browser.newPage({
    locale: "zh-CN", viewport: { width: 320, height: 740 }, isMobile: true,
    hasTouch: true, serviceWorkers: "block",
    userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 Version/18.5 Mobile/15E148 Safari/604.1",
  });
  const changes = [];
  await page.route("https://jmux.test/**", async route => {
    const request = route.request();
    const target = new URL(request.url());
    if (target.pathname === api + "/changes") {
      const body = request.postDataJSON();
      assert.equal(body.attachment, view.attachment);
      assert.equal(body.expectedRoot, cwd);
      changes.push(body);
      return route.fulfill({ json: body.path
        ? { patch: "@@ -1 +1 @@\n-before\n+after\n", truncated: false }
        : { repository: true, branch: "dev", files: [
          { scope: "unstaged", path: "src/app.ts", added: 1, removed: 1 },
          { scope: "untracked", path: "new.txt" },
        ] } });
    }
    const result = await route.fetch({ url: base + target.pathname + target.search });
    await route.fulfill({ response: result });
  });
  await page.routeWebSocket("**/ws", ws => {
    ws.onMessage(raw => {
      const frame = JSON.parse(raw);
      ws.send(JSON.stringify({ kind: "task.snapshot", threadId: frame.threadId, revision: frame.revision }));
    });
    ws.send(JSON.stringify({ type: "server_hello", protocolVersion: 2, bootId: "fixture" }));
  });
  const button = name => page.getByRole("button", { name, exact: true });
  const panelBack = () => page.getByRole("dialog").getByRole("button", { name: "返回", exact: true }).click();
  await page.goto("https://jmux.test/#/pair");
  await button("安装应用").click();
  await page.getByRole("dialog", { name: "安装 JMux" }).getByText(/在 Safari 打开/).waitFor();
  await button("关闭").click();

  await page.goto("https://jmux.test/#/codex-task/" + id);
  await page.reload();
  await page.locator("[data-phase=live]").waitFor();
  const editor = page.locator(".conversation footer textarea");
  await editor.fill("保留这条草稿");
  await button("打开工作区").click();
  await page.getByRole("dialog").getByText("dev", { exact: true }).waitFor();
  await button("变更").click();
  await page.getByRole("button", { name: /src\/app\.ts/ }).click();
  await page.getByText("+after", { exact: true }).waitFor();
  assert.equal(changes.at(-1).scope, "unstaged");
  assert.equal(changes.at(-1).path, "src/app.ts");
  await panelBack();
  await button("new.txt").click();
  await page.getByRole("dialog", { name: "文件" }).getByText("export const ready = true;", { exact: true }).waitFor();
  await panelBack();
  await panelBack();
  await button("文件").click();
  await page.getByRole("dialog").getByRole("button", { name: /app\.ts/ }).click();
  await page.getByText("export const ready = true;", { exact: true }).waitFor();
  await panelBack();
  await button("在其他项目新建会话").click();
  await page.getByRole("heading", { name: "新建", exact: true }).waitFor();
  await button("返回").click();
  await page.locator("[data-phase=live]").waitFor();
  assert.equal(await editor.inputValue(), "保留这条草稿");
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  console.log("手机工作区的分支、差异、文件、项目切换和安装引导通过");
}, (path, request, response, state) => {
  if (path === "/api/auth/status") return { isAuthenticated: true, hasBoundDevices: true, user: { id: 1 } };
  if (path.endsWith("/capabilities")) return {
    bootId: "fixture", platform: "linux", protocolVersion: 2, assetRevision: state.revision,
    capabilities: { taskRead: true, codexControl: true, taskWrite: true, fileRead: true, gitChanges: true, terminalWrite: true },
  };
  if (path === api) return view;
  if (path === api + "/files") return { entries: [{ name: "app.ts", kind: "file" }], hasMore: false };
  if (path === api + "/file") return { content: "export const ready = true;" };
});
