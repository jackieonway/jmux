import assert from "node:assert/strict";
import { run } from "./server.mjs";

const api = "/api/jmux/codex-remote";
const distro = {
  id: "wsl-project", host: "WSL · Ubuntu-24.04", hostKey: "wsl",
  label: "WSL 备注", available: true, writable: false, archiveRead: true, showEmpty: true,
};
const uncRoots = ["\\\\wsl.localhost\\Ubuntu-24.04\\home\\user\\frontend", "\\\\wsl.localhost\\Ubuntu-24.04\\home\\user\\trace"];
const windows = {
  ...distro, id: "unc-project", host: "Windows · Ubuntu-24.04", hostKey: "windows",
  label: "UNC 备注", desktopProjectId: "desktop-unc",
  kind:"wsl-unc", platform:"windows", writable:true, projectRoots:uncRoots,
};
const empty = { ...windows, id: "empty-project", label: "空工作区备注", desktopProjectId: "desktop-empty" };
const localRoot = "C:\\Work\\checked";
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
  await page.waitForFunction(() => document.querySelector(".chips button")?.textContent?.trim() === "全部 4");
  assert.equal(await toggle(windows.label).count(), 1);
  await toggle(windows.label).tap();
  const namedGroup = page.locator("section.project").filter({ has: toggle(windows.label) });
  await namedGroup.getByText("换目录前的会话", { exact: true }).waitFor();
  await namedGroup.getByText("UNC 会话", { exact: true }).waitFor();
  assert.equal(await toggle("old-repo").count(), 0);
  await namedGroup.getByText(/原会话目录/).waitFor();
  await namedGroup.getByRole("list", {name:"项目目录"}).getByText(uncRoots[0], {exact:true}).waitFor();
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
  assert.equal(await page.getByRole("button", { name:"新建会话 · UNC 备注", exact:true }).count(),0);
  await page.getByRole("button", { name:"未归档", exact:true }).tap();
  const heading = page.locator(".project-heading").filter({has:toggle(windows.label)});
  const create = heading.getByRole("button", {name:"新建会话 · UNC 备注",exact:true});
  await create.waitFor();
  assert.equal(await heading.evaluate(el => el.querySelector(".project-create")?.nextElementSibling?.className),
    "project-chevron");
  assert.equal(await heading.locator(".project-device").getAttribute("data-wsl"),"true");
  await create.tap();
  assert.match(page.url(), /#\/new\/project$/);
  const root = page.getByRole("combobox", {name:"项目目录", exact:true});
  assert.deepEqual(await root.locator("option").allTextContents(), uncRoots);
  await root.selectOption("1");
  await page.getByRole("button", {name:"创建 Codex 任务", exact:true}).tap();
  let submitted;
  await page.route("**" + api + "/" + windows.id + "/start", route => {
    submitted = route.request().postDataJSON();
    return route.fulfill({status:201,json:{data:{kind:"remote",workspaceId:windows.id,id:"created"}}});
  });
  await page.getByRole("button", {name:"确认创建", exact:true}).tap();
  await page.waitForURL("**/#/codex-remote/unc-project/created");
  assert.equal(submitted.cwd,uncRoots[1]);
  assert.equal(submitted.directoryId,"root-proof-1");
  assert.equal(submitted.prompt,"");

  await page.goto(base + "/#/codex");
  await page.getByRole("button", {name:"新建会话 · Windows 项目",exact:true}).tap();
  await page.getByRole("button", {name:"创建 Codex 任务", exact:true}).tap();
  await page.route("**/api/providers/dedicated", route => {
    submitted = route.request().postDataJSON();
    return route.fulfill({status:201,json:{data:{kind:"codex",id:"local-created"}}});
  });
  await page.getByRole("button", {name:"确认创建", exact:true}).tap();
  await page.waitForURL("**/#/codex-task/local-created");
  assert.equal(submitted.cwd,localRoot);
  assert.equal(submitted.rootId,"work");
  assert.equal(submitted.directoryId,"local-proof");
  console.log("WSL 和 UNC 项目分组、归档、历史及按当前根新建 Windows 和 WSL 会话通过");
}, (path, req, res, state) => {
  if (path === "/api/jmux/capabilities") return {
    platform: "windows", protocolVersion: 2, bootId: "demo", assetRevision: state.revision,
    capabilities: { taskRead: true, codexControl: true, remoteCodex: true, taskWrite: true, terminalWrite:true },
  };
  if (path === api) return { workspaces: [distro, windows, empty] };
  if (path === "/api/providers/fs/dir-suggestions") {
    const params = new URL(req.url,"http://localhost").searchParams;
    const roots = [{id:"drive",path:"C:\\"},{id:"work",path:"C:\\Work"}];
    if (params.get("prefix") === "~") return {data:{home:"C:\\Users\\Fixture",roots,suggestions:[]}};
    assert.equal(params.get("rootId"),"work");
    assert.equal(params.get("prefix"),localRoot);
    return {data:{home:"C:\\Work", current:localRoot,rootId:"work",directoryId:"local-proof",exact:true,suggestions:[],entries:[]}};
  }
  if (path === api + "/" + windows.id + "/directories") {
    const prefix = new URL(req.url,"http://localhost").searchParams.get("prefix");
    assert(uncRoots.includes(prefix));
    return {data:{platform:"windows",rootId:windows.id,home:uncRoots[0],current:prefix,
      directoryId:"root-proof-" + uncRoots.indexOf(prefix),suggestions:[],entries:[],exact:true}};
  }
  if (path === api + "/" + windows.id + "/models") return {models:[{model:"fixture",efforts:[]}]};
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
      { id: "local-root-task", cwd: localRoot, title: "本机会话", status: "notLoaded",
        desktopProject: { id: "desktop-local", name: "Windows 项目", roots:[localRoot] } },
    ],
  };
  if (path.startsWith("/api/jmux/codex-tasks")) return { tasks: [] };
});
