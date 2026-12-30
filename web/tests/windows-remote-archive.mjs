import assert from "node:assert/strict";
import { run } from "./server.mjs";

// 不连接真实主机。故意让多台主机共用线程标识，并关闭本机控制服务。
const api = "/api/jmux/codex-remote";
const cwd = "D:\\work\\demo";
const id = "a".repeat(64);
const savedId = "b".repeat(64);
const workspaces = ["primary", "other", "readonly", "legacy"].map(host => ({
  id: host, hostKey: host, host, label: host, available: true, platform: "windows",
  writable: host !== "readonly", archiveRead: true, archiveWrite: host !== "legacy", account: true,
}));
let taskWrite = true;
let location = "active";
let revision = "1".repeat(64);
const posts = [];
let release;
let acknowledge;
const submitted = new Promise(resolve => { acknowledge = resolve; });

await run(async ({ browser, base, state }) => {
  const page = await browser.newPage({locale:"zh-CN", viewport:{width:360,height:800}, hasTouch:true});
  page.setDefaultTimeout(8000);
  await page.clock.install();
  const button = name => page.getByRole("button", {name, exact:true});
  const project = host => page.locator(".remote-project").filter({
    has:page.locator(".project-host").filter({hasText:host}),
  });
  const expand = async host => {
    const toggle = project(host).locator(".project-toggle");
    if (await toggle.getAttribute("aria-expanded") !== "true") await toggle.click();
  };
  const row = (host, title) => project(host).locator(".task-swipe").filter({hasText:title});
  const current = row("primary", "测试会话");
  const menu = async () => {
    await current.locator(".session-more").click();
    await page.getByRole("dialog").getByText("primary · " + cwd, {exact:true}).waitFor();
  };
  const archived = async () => {
    await button("已归档").click();
    await expand("primary");
    await menu();
  };
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.goto(base + "/#/codex");
  for (const host of workspaces) await expand(host.id);
  assert.equal(await page.locator(".session-more").count(), 2);
  for (const label of ["正在运行", "等待审批", "版本缺失"]) {
    assert.equal(await row("primary", label).locator(".session-more").count(), 0);
  }
  assert.equal(await project("readonly").locator(".session-more").count(), 0);
  assert.equal(await project("legacy").locator(".session-more").count(), 0);

  await menu();
  await button("归档").click();
  await page.getByText(/远程会话已变化/).waitFor();
  assert.equal(posts.length, 1);
  await button("刷新").click();
  await page.getByText(/远程会话已变化/).waitFor({state:"hidden"});
  await menu();
  await button("归档").evaluate(el => { el.click(); el.click(); });
  await page.locator(".session-progress").waitFor();
  await submitted;
  assert(await button("已归档").isDisabled());
  assert(await row("other", "测试会话").locator(".session-more").isDisabled());
  assert.equal(posts.length, 2);
  release();
  await row("primary", "正在运行").waitFor();
  await current.waitFor({state:"hidden"});
  await row("other", "测试会话").waitFor();
  await archived();
  await button("恢复").click();
  await page.locator(".archive-summary").filter({hasText:"归档会话 · 0 条"}).waitFor();
  await button("未归档").click();
  await expand("primary");
  await menu();
  await button("归档").click();
  await current.waitFor({state:"hidden"});
  await archived();
  await button("删除").click();
  await button("取消").click();
  assert.equal(posts.length, 4);
  await button("删除").click();
  await button("确认删除").click();
  await page.getByText(/删除结果未确认/).waitFor();
  await page.clock.fastForward(10500);
  await page.getByText(/删除结果未确认/).waitFor({state:"hidden"});
  await menu();
  assert.equal(posts.length, 5);
  await button("删除").click();
  await button("确认删除").click();
  await page.getByText(/远程会话校验失败，操作未发送/).waitFor();
  await menu();
  await button("删除").click();
  await button("确认删除").click();
  await current.waitFor({state:"hidden"});
  assert.deepEqual(posts.map(p => p.action), ["archive", "archive", "restore", "archive", "delete", "delete", "delete"]);
  assert.equal(new Set(posts.map(p => p.operationId)).size, posts.length);
  assert.equal(state.writes.length, posts.length);
  assert(!state.requests.some(path => path.startsWith("/api/jmux/codex-tasks")));

  taskWrite = false;
  location = "active";
  await page.reload();
  await expand("primary");
  await current.waitFor();
  assert.equal(await page.locator(".session-more").count(), 0);
  assert.deepEqual(errors, []);
  console.log("远程归档、恢复、删除二次确认、版本变化、只读和忙碌保护、同 ID 隔离与未知结果不重发通过");
}, (url, req, res, state) => {
  if (url === "/api/jmux/capabilities") return {
    protocolVersion:2, assetRevision:state.revision, bootId:"archive-test", platform:"windows",
    capabilities:{contractVersion:1, remoteCodex:true, taskRead:true, taskWrite, codexControl:false},
  };
  if (url === api) return {workspaces};
  if (url.startsWith(api + "/summary/")) {
    const host = url.split("/").at(-1);
    const archived = new URL(req.url, "http://localhost").searchParams.get("archived") === "true";
    const base = {cwd, status:archived ? "notLoaded" : "idle", archiveRevision:revision, updatedAt:10};
    const threads = [];
    const shown = host === "primary" ? location === (archived ? "archived" : "active") : !archived;
    if (shown) threads.push({...base, id:archived ? savedId : id, title:"测试会话"});
    if (!archived && host === "primary") threads.push(
      {...base,id:"run",title:"正在运行",status:"active"},
      {...base,id:"wait",title:"等待审批",status:"waiting"},
      {...base,id:"missing",title:"版本缺失",archiveRevision:undefined},
    );
    return {archived,projects:[{id:host,threads,hasMore:false}]};
  }
  if (!url.startsWith(api + "/")) return;
  assert.equal(req.method, "POST");
  assert.equal(url, api + "/primary/" + (location === "active" ? id : savedId) + "/archived");
  assert.equal(req.headers["x-jmux-protocol"], "2");
  assert.equal(req.headers["x-jmux-assets"], state.revision);
  assert.equal(req.headers["x-jmux-boot"], "archive-test");
  assert.equal(req.headers["x-jmux-view"], undefined);
  let raw = "";
  req.on("data", chunk => raw += chunk);
  req.on("end", () => {
    const body = JSON.parse(raw);
    const {operationId,action} = body;
    assert.match(operationId, /^[a-f0-9-]{36}$/);
    assert.deepEqual(body, {action,operationId,expectedRoot:cwd,archiveRevision:revision,
      ...(action === "delete" ? {confirmed:true} : {})});
    posts.push(body);
    const done = () => {
      location = {archive:"archived", restore:"active", delete:"deleted"}[action];
      res.writeHead(200).end(JSON.stringify({ok:true}));
    };
    if (posts.length === 1) {
      revision = "2".repeat(64);
      res.writeHead(409).end("{}");
    } else if (posts.length === 2) {
      release = done;
      acknowledge();
    } else if (posts.length === 5) {
      res.writeHead(502).end("{}");
    } else if (posts.length === 6) {
      res.writeHead(502).end(JSON.stringify({code:"ARCHIVE_CHECK_FAILED"}));
    } else done();
  });
  return false;
});
