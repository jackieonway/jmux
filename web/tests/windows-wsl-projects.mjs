import assert from "node:assert/strict";
import { run } from "./server.mjs";

const api = "/api/jmux/codex-remote";
const distro = {
  id: "wsl-project", host: "WSL · Ubuntu-24.04", hostKey: "wsl",
  label: "WSL 备注", available: true, writable: false, archiveRead: true, showEmpty: true,
};
const windows = {
  ...distro, id: "unc-project", host: "Windows · Ubuntu-24.04", hostKey: "windows",
  label: "UNC 备注", desktopProjectId: "desktop-unc",
};
const empty = { ...windows, id: "empty-project", label: "空工作区备注", desktopProjectId: "desktop-empty" };
const task = { id: "session", title: "WSL 会话", status: "notLoaded", updatedAt: 12 };

await run(async ({ browser, base, state }) => {
  const page = await browser.newPage({
    locale: "zh-CN", viewport: { width: 393, height: 800 }, hasTouch: true, isMobile: true,
  });
  page.setDefaultTimeout(6000);
  await page.goto(base + "/#/codex");
  const toggle = name => page.locator(".project-toggle").filter({ hasText: name });
  for (const project of [distro, windows, empty]) {
    await toggle(project.label).waitFor();
  }
  await page.waitForFunction(() => document.querySelector(".chips button")?.textContent?.trim() === "全部 3");
  assert.equal(await toggle(windows.label).count(), 1);
  await toggle(windows.label).tap();
  const namedGroup = page.locator("section.project").filter({ has: toggle(windows.label) });
  await namedGroup.getByText("换目录前的会话", { exact: true }).waitFor();
  await namedGroup.getByText("UNC 会话", { exact: true }).waitFor();
  assert.equal(await toggle("old-repo").count(), 0);
  await namedGroup.getByRole("button", { name: /UNC 会话/ }).tap();
  await page.getByText("UNC 只读历史", { exact: true }).waitFor();
  await page.getByRole("button", { name: "返回会话列表", exact: true }).tap();
  await toggle(empty.label).tap();
  await page.getByText("没有匹配的任务", { exact: true }).waitFor();

  const search = page.getByRole("searchbox");
  await search.fill("UNC 备注");
  await toggle(windows.label).waitFor();
  assert.equal(await toggle(distro.label).count(), 0);
  assert.equal(await toggle(empty.label).count(), 0);
  await search.fill("");

  await toggle(distro.label).tap();
  await page.getByRole("button", { name: /WSL 会话/ }).tap();
  await page.getByText("只读历史可见", { exact: true }).waitFor();
  assert.equal(await page.getByRole("textbox").count(), 0);
  await page.getByRole("button", { name: "返回会话列表", exact: true }).tap();

  await page.getByRole("button", { name: "已归档", exact: true }).tap();
  await toggle(windows.label).waitFor();
  assert.equal(await toggle(empty.label).count(), 0);
  assert(state.requests.includes(api + "/summary/" + distro.id + "?archived=true"));
  assert(state.requests.includes(api + "/summary/" + windows.id + "?archived=true"));
  assert.deepEqual(state.writes, []);
  console.log("WSL 和 UNC 备注、多来源汇总、空项目、搜索、只读历史和归档通过");
}, (path, req, res, state) => {
  if (path === "/api/jmux/capabilities") return {
    platform: "windows", protocolVersion: 2, bootId: "demo", assetRevision: state.revision,
    capabilities: { taskRead: true, codexControl: true, remoteCodex: true, taskWrite: true },
  };
  if (path === api) return { workspaces: [distro, windows, empty] };
  if (path.startsWith(api + "/summary/")) {
    const archived = new URL(req.url, "http://localhost").searchParams.get("archived") === "true";
    const projects = path.endsWith(distro.id)
      ? [{ id: distro.id, threads: archived ? [] : [task], hasMore: false }]
      : [{ id: windows.id, threads: [{ ...task, title: "UNC 会话" }], hasMore: false },
         { id: empty.id, threads: [], hasMore: false }];
    return { archived, projects };
  }
  if (path === api + "/" + distro.id + "/" + task.id) return {
    messages: [{ role: "assistant", text: "只读历史可见" }], hasMore: false, archived: false,
  };
  if (path === api + "/" + windows.id + "/" + task.id) return {
    messages: [{ role: "assistant", text: "UNC 只读历史" }], hasMore: false, archived: false,
  };
  if (path === "/api/jmux/codex-tasks/catalog" && !req.url.includes("archived=true")) return {
    tasks: [
      { id: "old-session", cwd: "D:\\\\old\\\\old-repo", title: "换目录前的会话", status: "notLoaded",
        desktopProject: { id: "desktop-unc", name: "UNC 备注" } },
    ],
  };
  if (path.startsWith("/api/jmux/codex-tasks")) return { tasks: [] };
});
