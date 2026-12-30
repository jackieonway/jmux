import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run, openArchive, leaveArchive } from "./server.mjs";

// 仅使用隔离服务器与合成数据。关闭本机控制服务，保留本机下载与终端能力，验证远端边界。
const api = "/api/jmux/codex-remote";
const workspace = {
  id: "atlas-dev",
  hostKey: "dev-one",
  host: "dev-linux",
  label: "atlas-web",
  platform: "linux",
  available: true,
  conversation: true,
  writable: true,
  account: true,
  archiveRead: true,
};
const first = "a".repeat(64);
const fresh = "b".repeat(64);
const archivedThread = "d".repeat(64);
let retryOlder = true;
const baseOf = id => api + "/" + workspace.id + "/" + id;
const route = id => "#/codex-remote/" + workspace.id + "/" + id;
const cwd = "/work/atlas-web";
const objective = "修复搜索栏被键盘遮挡的问题";
const title = "移动端搜索栏布局";
const view = {
  id: first, title, cwd, revision: 8, attachment: "view-atlas-a",
  status: "idle", activeTurnId: null, lastStoredTurnId: "previous",
  activeFlags: [], prompts: [], actions: ["send"], interruption: null,
  nextCursor: "page-before",
  messages: [
    { id: "input", turnId: "previous", type: "userMessage", text: "帮我检查一下窄屏下的搜索栏。软键盘弹出时看不到搜索结果了。" },
    { id: "summary", turnId: "previous", type: "reasoning", summary: ["对比键盘弹出前后的可视高度。"], text: "不展示的内部字段" },
    { id: "test", turnId: "previous", type: "commandExecution", command: "npm run test:mobile", commandStatus: "completed", exitCode: 0, output: "6 项布局检查通过" },
    { id: "reply", turnId: "previous", type: "agentMessage", text: "已经复现。**搜索结果**仍按原窗口高度定位。\n\n建议根据可视区域调整列表高度，并保留当前筛选条件。" },
  ],
};
const next = {
  ...view, id: fresh, attachment: "view-atlas-b", revision: 1,
  title: "空白会话", messages: [], nextCursor: null, lastStoredTurnId: null,
};
let goal = { threadId: first, objective, status: "active", timeUsedSeconds: 85 };
const approval = {
  kind: "approval", token: "approve-mobile", choices: ["decline"],
  description: "npm run test:device\n在连接的设备上运行触屏用例。",
};
const note = Buffer.from("测试尺寸 393 × 852", "utf8");
const posts = [];
const historyPages = [];
const update = { type: "agentMessage", turnId: "previous", id: "update", text: "竖屏布局已验证。" };
const middle = { type: "agentMessage", turnId: "previous", id: "middle", text: "正在准备横屏布局检查。" };
let lastVersion, restart = false;
const ids = new Set();
const calls = suffix => posts.filter(p => p.suffix === suffix);
let authenticated = true;
const preview = process.env.JMUX_PREVIEW_DIR;

await run(async ({ browser, base, state }) => {
  const p = await browser.newPage({
    locale: "zh-CN", viewport: { width: 393, height: 852 }, isMobile: true, hasTouch: true,
  });
  p.setDefaultTimeout(8500);
  const errors = [], sockets = [];
  p.on("pageerror", e => errors.push(e.message));
  p.on("websocket", ws => sockets.push(ws.url()));
  const button = name => p.getByRole("button", { name, exact: true });
  const chat = p.locator(".detail.conversation");
  const editor = chat.locator("#msg");
  const send = chat.locator("#send");
  const timeline = chat.locator(".timeline");
  const live = () => p.locator('.conversation[data-phase="live"]').waitFor();
  const shot = async name => {
    assert(await chat.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
    if (!preview) return;
    await mkdir(preview, { recursive: true });
    await p.evaluate(async () => { await document.fonts.ready; document.activeElement?.blur(); });
    await p.screenshot({ path: join(preview, "remote-parity-" + name + ".png"), animations: "disabled" });
  };
  await p.goto(base + "/#/codex");
  await p.getByText("远程内容加载失败，正在自动重试。").waitFor();
  assert.equal(await button("更早会话 · " + workspace.host).count(), 0);
  await button("重试").click();
  await p.locator(".remote-project:visible").filter({hasText:"older-project"}).waitFor();
  await openArchive(p);
  // 即使首个批次没有可展示的记录，也能继续加载归档。
  await p.locator(".archive-summary").waitFor();
  await p.locator(".remote-project .project-toggle").click();
  await p.getByText("其他目录的归档会话").click();
  await p.getByText("远程归档正文").waitFor();
  assert.equal(await editor.count(), 0);
  assert.equal(posts.length, 0);
  await button("返回会话列表").click();
  await leaveArchive(p);
  await p.locator(".remote-project:visible").filter({hasText:"atlas-web"}).locator(".project-toggle").click();
  const other = p.locator(".remote-project:visible").filter({hasText:"older-project"});
  await other.locator(".project-toggle").click();
  await other.locator(".project-location").filter({hasText:"/work/older-project"}).waitFor();
  assert.equal(await p.locator(".remote-project:visible").count(), 2);
  assert.equal(await p.locator(".remote-project .task-card").count(), 2);
  await p.locator(".remote-project .task-card").filter({hasText:title}).click();
  await live();
  assert.equal(new URL(p.url()).hash, route(first));
  await chat.locator(".project-host").filter({ hasText: workspace.host }).waitFor();
  await chat.locator(".project-name").filter({hasText:cwd}).waitFor();
  await chat.locator(".goal-bar").filter({ hasText: objective }).waitFor();
  await chat.locator(".model-summary").filter({ hasText: "gpt-5-mini" }).waitFor();
  await timeline.locator(".markdown strong").filter({ hasText: "搜索结果" }).waitFor();
  for (const name of ["打开终端", "归档", "下载"]) assert.equal(await button(name).count(), 0);
  assert.equal(await chat.locator(".terminal-pane, .remote-attach").count(), 0);
  await shot("01-chat");

  // 首屏和未变化轮询只读取近期快照，用户明确点击后才能取旧页。
  const more = button("更早消息");
  const prior = timeline.getByText("上一次的布局检查", { exact: true });
  await more.waitFor();
  const ping = await p.waitForResponse(response =>
    response.url().endsWith(baseOf(first) + "/control") &&
    response.request().postDataJSON().action === "refresh",
  );
  assert.equal((await ping.json()).unchanged, true);
  await editor.fill("重连前草稿");
  restart = true;
  await p.locator('.conversation[data-phase="lost"]').waitFor();
  await live();
  assert.equal(await editor.inputValue(),"重连前草稿");
  assert.equal(calls("messages").length,0);
  await editor.fill("");
  assert.deepEqual(historyPages, []);
  assert.equal(await prior.count(), 0);
  await timeline.evaluate(el => { el.scrollTop = 0; });
  await shot("08-recent");
  const twice = locator => locator.evaluate(button => { button.click(); button.click(); });
  await twice(more);
  const retry = timeline.getByRole("button", { name: /重试/ });
  await retry.waitFor();
  assert.deepEqual(historyPages, ["page-before"]);
  await timeline.locator(".markdown strong").filter({ hasText: "搜索结果" }).waitFor();
  await twice(retry);
  await prior.waitFor();
  await timeline.locator("img").nth(1).waitFor();
  assert.equal(await timeline.locator("img").count(), 2);
  await timeline.locator("img").evaluateAll(images => Promise.all(images.map(image => image.decode())));
  assert.equal(await timeline.getByText("图片不可用").count(), 0);
  await more.waitFor();
  assert.deepEqual(historyPages, ["page-before", "page-before"]);
  assert.equal(await timeline.locator(".mine").count(), 1);
  assert.equal(await timeline.getByText("过期的首条内容").count(), 0);
  await timeline.evaluate(el => { el.scrollTop = 0; });
  await shot("09-earlier");

  // 新快照向前滑动一条，保留展开的旧页和已经离开最近窗口的首条消息。
  const original = view.messages.shift();
  view.messages.push(update);
  view.nextCursor = "recent-boundary";
  view.revision++;
  await timeline.getByText("竖屏布局已验证。", { exact: true }).waitFor();
  assert.equal(await prior.count(), 1);
  assert.equal(await timeline.getByText(original.text, { exact: true }).count(), 1);
  assert.equal(await timeline.locator(".thought").count(), 1);
  assert.equal(historyPages.length, 2);
  await twice(more);
  await more.waitFor({ state: "detached" });
  assert.deepEqual(historyPages, ["page-before", "page-before", "page-oldest"]);
  assert.equal(await prior.count(), 1);
  await timeline.locator(".thought summary").click();
  await timeline.locator(".thought-text").filter({ hasText: "可视高度" }).waitFor();
  assert(!(await chat.textContent()).includes("不展示的内部字段"));
  await timeline.locator(".commands summary").click();
  await timeline.locator(".tool-output").filter({ hasText: "6 项布局检查通过" }).waitFor();
  await shot("02-history");
  await timeline.locator(".commands summary").click();
  await timeline.locator(".thought summary").click();
  await timeline.evaluate(el => { el.scrollTop = el.scrollHeight; });

  await button("暂停").click();
  await button("继续").click();
  await button("暂停").waitFor();
  await editor.fill("/goal");
  await p.getByRole("option", { name: "/goal" }).click();
  const sheet = p.getByRole("dialog", { name: "内置命令" });
  const updated = "验证搜索栏在竖屏与横屏切换后仍然可见";
  await sheet.getByLabel("目标内容").fill(updated);
  await button("设置目标").click();
  await sheet.getByText("目标已设置：" + updated, { exact: true }).waitFor();
  await button("关闭").click();
  await chat.locator(".goal-bar").filter({ hasText: updated }).waitFor();
  assert.deepEqual(calls("commands").map(c => c.body.command), ["goal_pause", "goal_resume", "goal"]);

  await chat.locator(".model-summary").click();
  await p.locator(".model-picker-list button").filter({ hasText: "gpt-5.2" }).click();
  await button("高").click();
  assert.equal(await button("高").getAttribute("aria-pressed"), "true");
  await shot("03-model");
  await button("关闭").click();
  await button("技能与命令").click();
  const palette = p.locator(".command-palette");
  await palette.getByText("/mobile-check", { exact: true }).click();
  await palette.getByRole("button", { name: /内置命令/ }).click();
  await palette.getByText("/review", { exact: true }).waitFor();
  await shot("04-commands");
  await button("关闭").click();

  await editor.fill("$mobile");
  await p.getByRole("option", { name: /mobile-check/ }).waitFor();
  await editor.fill("@layout");
  await p.getByRole("option", { name: /layout.css/ }).waitFor();
  assert.equal(calls("files").at(-1).body.query, "layout");
  await editor.fill("@/outside/");
  await p.locator(".suggestions [role=alert]").waitFor();
  await editor.fill("");
  await button("文件").click();
  assert(await button("↑ " + cwd).isDisabled());
  await button("layout.css").click();
  await p.locator(".file-preview pre").filter({ hasText: "100dvh" }).waitFor();
  assert.equal(await p.locator(".download-actions, [download]").count(), 0);
  await shot("05-file");
  await button("插入引用").click();
  assert.equal((await editor.inputValue()).trim(), "@layout.css");
  await editor.press("End");
  await p.keyboard.insertText("请先验证竖屏，再检查横屏。");
  const choosing = p.waitForEvent("filechooser");
  await button("添加文件").click();
  await (await choosing).setFiles({ name: "尺寸.txt", mimeType: "text/plain", buffer: note });
  await chat.locator(".selection").filter({ hasText: "尺寸.txt" }).waitFor();
  await send.evaluate(b => { b.click(); b.click(); });
  await chat.locator("#interrupt").waitFor();
  // 两次快照完全不重叠，加载入口应在旧记录与新轮次之间。补齐后不再重复旧页。
  assert.equal(await prior.count(), 1);
  await more.waitFor();
  assert.equal(historyPages.length, 3);
  assert(await more.evaluate(el => el.previousElementSibling?.classList.contains("reply") &&
    el.nextElementSibling?.classList.contains("mine")));
  await twice(more);
  await timeline.getByText(middle.text, { exact: true }).waitFor();
  assert.equal(await timeline.getByText(update.text, { exact: true }).count(), 1);
  assert.equal(await prior.count(), 1);
  assert.equal(await more.count(), 0);
  assert.deepEqual(historyPages, ["page-before", "page-before", "page-oldest", "gap"]);
  assert.equal(calls("messages").length, 1);
  const initial = calls("messages")[0].body;
  assert.equal(initial.model, "gpt-5.2");
  assert.equal(initial.effort, "high");
  assert.deepEqual(initial.skillIds, ["mobile"]);
  assert.deepEqual(initial.attachments, [{ name: "尺寸.txt", mediaType: "text/plain", data: note.toString("base64") }]);
  assert.equal(initial.text, "@" + cwd + "/layout.css 请先验证竖屏，再检查横屏。");
  assert.equal(initial.expectedTurnId, null);
  assert.equal(initial.lastStoredTurnId, "previous");
  assert.equal(await editor.inputValue(), "");
  await editor.fill("同时检查筛选项是否保留。");
  await shot("06-running");
  await send.click();
  await chat.locator(".pending").waitFor();
  assert.equal(calls("messages")[1].body.expectedTurnId, "running");
  assert.equal(calls("messages")[1].body.lastStoredTurnId, "running");
  assert(await chat.locator("#interrupt").isDisabled());
  await chat.locator(".pending").click();
  await button("拒绝").waitFor();
  assert.equal(await button("同意").count(), 0);
  await shot("07-approval");
  await button("拒绝").evaluate(b => { b.click(); b.click(); });
  await chat.locator(".pending").waitFor({ state: "detached" });
  const replies = calls("prompts/" + approval.token);
  assert.equal(replies.length, 1);
  assert.equal(replies[0].body.answer, "decline");
  p.once("dialog", d => d.dismiss());
  await chat.locator("#interrupt").click();
  assert.equal(calls("interrupt").length, 0);
  p.once("dialog", d => d.accept());
  await chat.locator("#interrupt").click();
  await chat.locator("#interrupt").waitFor({ state: "detached" });
  assert.equal(calls("interrupt").length, 1);

  // 新建空白会话仍在原授权主机，不能复用旧视图、旧历史或本机命令。
  await editor.fill("/clear");
  await p.getByRole("option", { name: "/clear" }).click();
  p.once("dialog", d => d.accept());
  await sheet.getByRole("button", { name: /新建空白会话/ }).click();
  await chat.locator("h1").filter({ hasText: next.title }).waitFor();
  await live();
  assert.equal(new URL(p.url()).hash, route(fresh));
  assert.equal(await prior.count(), 0);
  assert.equal(await more.count(), 0);
  assert.equal(await timeline.locator(".thought,.commands,.reply,.mine").count(), 0);
  assert.equal(await editor.inputValue(), "");
  // 低于已确认版本的回执不得重开编辑权限，重新加载后再验证撤销。
  next.revision = 0;
  await p.locator('.conversation[data-phase="changed"]').waitFor();
  assert(await send.isDisabled());
  assert(posts.some(c => c.id === first && c.body.action === "release"));
  next.revision = 1;
  // 同一 Windows 客户端连接 Windows 主机时，只能列出远端授权盘。
  workspace.platform = "windows";
  workspace.host = "dev-windows";
  next.cwd = "X:\\work";
  await p.reload();
  await live();
  await button("文件").click();
  await button("↑ " + next.cwd).click();
  await button("↑ X:\\").click();
  await button("Y:\\").waitFor();
  assert.equal(await button("D:\\").count(), 0);
  await button("Y:\\").click();
  await button("readme.txt").click();
  await p.getByText("remote drive preview", { exact: true }).waitFor();
  await button("插入引用").click();
  assert.equal(await chat.locator(".reference-tags span").getAttribute("title"), "Y:\\readme.txt");
  authenticated = false;
  await p.locator(".gate").waitFor();
  assert.equal(await editor.count(), 0);
  assert(!state.requests.some(url => /codex-tasks|\/downloads\/|view-atlas-|\/shell|\/providers\//.test(url)));
  assert(state.writes.every(url => [first, fresh].some(id => url.startsWith(baseOf(id) + "/"))));
  assert.deepEqual(sockets, []);
  assert.deepEqual(errors, []);
  console.log("远程共用会话、按需历史、失败重试、刷新去重与摘要、模型和强度、目标、技能、文件和附件、追加停止、审批、空白会话与撤销通过");
}, (url, req, res, state) => {
  if (url === "/api/auth/status")
    return { isAuthenticated: authenticated, user: authenticated ? { id: 1 } : null };
  if (url === "/api/jmux/capabilities") return {
    assetRevision: state.revision, protocolVersion: 2, bootId: "remote-test", platform: "windows",
    capabilities: {
      contractVersion: 1, taskRead: true, taskWrite: true, codexControl: false, remoteCodex: true,
      taskGoal: true, taskModels: true, fileRead: true, upload: true, approval: true,
      taskTerminal: true, terminalWrite: true, download: true,
    },
  };
  if (url === api) return { workspaces: [workspace] };
  const params = new URL(req.url, "http://localhost").searchParams;
  const archived = params.get("archived") === "true";
  const recent = { id:first, title, cwd, status:"idle", updatedAt:100 };
  if (url === api + "/summary/" + workspace.id) {
    return {archived,projects:[{id:workspace.id,threads:archived ? [] : [recent],
      hasMore:true,nextCursor:archived ? "archived/+page" : "older/+page"}]};
  }
  if (url === api + "/" + workspace.id) {
    assert.equal(params.get("cursor"), archived ? "archived/+page" : "older/+page");
    if (archived) return {archived,threads:[{...recent,id:archivedThread,cwd:"/srv/reports",title:"其他目录的归档会话"}],hasMore:false};
    if (retryOlder) {
      retryOlder = false;
      res.writeHead(503).end("{}");
      return false;
    }
    return {archived,threads:[recent,{...recent,id:"c".repeat(64),cwd:"/work/older-project",title:"另一项目的旧会话"}],hasMore:false};
  }
  if (url === baseOf(archivedThread)) {
    assert(archived);
    return {archived,hasMore:false,messages:[{role:"user",text:"远程归档正文"}]};
  }
  if (!url.startsWith(api + "/")) return;
  const current = url.startsWith(baseOf(first) + "/") ? view : next;
  const { id, attachment } = current;
  assert(url.startsWith(baseOf(id) + "/"));
  const suffix = url.slice(baseOf(id).length + 1);
  if (req.method === "GET") {
    assert.equal(req.headers["x-jmux-view"], attachment);
    switch (suffix) {
      case "models": return {
        currentModel: "gpt-5-mini", currentEffort: "medium",
        models: [
          { model: "gpt-5-mini", efforts: ["low", "medium"], default: true },
          { model: "gpt-5.2", efforts: ["low", "medium", "high"], defaultEffort: "medium" },
        ],
      };
      case "skills": return { skills: [{ id: "mobile", name: "mobile-check", scope: "project", description: "检查移动端布局与交互" }] };
      case "goal": return { goal: id === first ? goal : null };
      case "history": {
        assert.equal(id, first);
        const cursor = new URL(req.url, "http://localhost").searchParams.get("cursor");
        historyPages.push(cursor);
        if (cursor === "page-oldest") return { messages: [], nextCursor: null };
        if (cursor === "gap") return { messages: [update, middle], nextCursor: "recent-boundary" };
        assert.equal(cursor, "page-before");
        if (historyPages.length === 1) {
          res.writeHead(503).end("{}");
          return false;
        }
        return {
          messages: [
            { type: "agentMessage", turnId: "earlier", id: "result", text: "上一次的布局检查",
              images: [{ kind: "recorded", index: 0 }] },
            { type: "imageView", turnId: "earlier", id: "second", images: [{kind: "recorded", index: 0}] },
            { ...view.messages[0], text: "过期的首条内容" },
          ],
          nextCursor: "page-oldest",
        };
      }
      case "item-image":
        assert.match(new URL(req.url, "http://localhost").searchParams.get("item"), /^earlier\/(result|second)$/);
        res.writeHead(200, { "content-type": "image/png" }).end(Buffer.from(
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aQt0AAAAASUVORK5CYII=", "base64",
        ));
        return false;
      default: assert.fail(suffix);
    }
  }
  assert.equal(req.method, "POST");
  let raw = "";
  req.setEncoding("utf8");
  req.on("data", chunk => { raw += chunk; });
  req.on("end", () => {
    const body = JSON.parse(raw);
    posts.push({ id, suffix, body });
    const json = data => res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(data));
    assert.equal(req.headers["x-jmux-boot"], "remote-test");
    assert.equal(req.headers["x-jmux-assets"], state.revision);
    assert.equal(req.headers["x-jmux-protocol"], "2");
    if (suffix === "file" || suffix === "files") {
      assert.equal(body.revision, current.revision);
      assert.equal(req.headers["x-jmux-view"], attachment);
      assert.equal(body.attachment, attachment);
      assert.equal(body.expectedRoot, current.cwd);
      assert(!body.download && !body.ticket);
      if (id === fresh) {
        const x = "X:\\", y = "Y:\\";
        if (suffix === "file") {
          assert.equal(body.browseRootId, "remote-y");
          assert.equal(body.path, y + "readme.txt");
          return json({content:"remote drive preview"});
        }
        assert.equal(body.browse, true);
        assert([next.cwd, x, y].includes(body.directory));
        assert.equal(body.browseRootId, body.directory === next.cwd ? undefined : body.directory === x ? "remote-x" : "remote-y");
        return json({fileRoots:[{id:"remote-x",path:x},{id:"remote-y",path:y}],
          entries:body.directory === y ? [{name:"readme.txt",kind:"file"}] : [],hasMore:false});
      }
      if (suffix === "files") {
        assert.equal(body.directory, cwd);
        return json({ entries: [{ kind: "file", name: "layout.css" }], hasMore: false });
      }
      assert.equal(body.path, cwd + "/layout.css");
      res.setHeader("x-jmux-download-size", "26");
      return json({ content: "main { height: 100dvh; }" });
    }
    assert.match(body.operationId, /^[0-9a-f-]{36}$/);
    assert(!ids.has(body.operationId));
    ids.add(body.operationId);
    if (suffix === "control") {
      assert(["attach", "refresh", "release"].includes(body.action));
      if (body.action !== "attach") assert.equal(body.attachment, attachment);
      if (body.action === "release") return json({ ok: true });
      assert.equal(body.paged, true);
      if (!authenticated) return res.writeHead(401).end("{}");
      // 切换后的旧服务只返回 view，不应继承上一会话的版本。
      if (id === fresh) {
        assert(body.historyVersion == null);
        return json({ view: current });
      }
      if (restart && body.action === "refresh") {
        restart = false;
        return res.writeHead(409).end(JSON.stringify({code:"CODEX_STALE"}));
      }
      if (body.action === "attach") lastVersion = undefined;
      assert.equal(body.historyVersion, lastVersion);
      const historyVersion = "v" + current.revision;
      if (historyVersion === lastVersion)
        return json({ unchanged: true, historyVersion, attachment });
      lastVersion = historyVersion;
      return json({ view: current, historyVersion });
    }
    assert.equal(id, first);
    assert.equal(req.headers["x-jmux-view"], attachment);
    assert.equal(body.attachment, attachment);
    assert.equal(body.revision, view.revision);
    assert.equal(body.expectedTurnId, view.activeTurnId);
    if (suffix !== "interrupt") assert.equal(body.lastStoredTurnId, view.lastStoredTurnId);
    if (suffix === "commands") {
      switch (body.command) {
        case "goal_pause": goal.status = "paused"; break;
        case "goal_resume": goal.status = "active"; break;
        case "goal": goal.objective = body.objective; break;
        case "clear": return json({ threadId: fresh });
        default: assert.fail(body.command);
      }
      return json({ result: { goal } });
    }
    view.revision++;
    if (suffix === "messages") {
      if (view.activeTurnId) {
        view.prompts = [approval];
        view.activeFlags = ["waitingOnApproval"];
      } else {
        view.status = "active";
        view.activeTurnId = view.lastStoredTurnId = "running";
        view.messages = [];
        view.nextCursor = "gap";
      }
      view.messages.push({ type: "userMessage", id: "msg-" + view.revision, turnId: "running", text: body.text });
    } else if (suffix === "prompts/" + approval.token) {
      view.prompts = [];
      view.activeFlags = [];
    } else if (suffix === "interrupt") {
      view.activeTurnId = null;
      view.status = "idle";
      view.interruption = "interrupted";
    } else assert.fail(suffix);
    res.writeHead(204).end();
  });
  return false;
});
