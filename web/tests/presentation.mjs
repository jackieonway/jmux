import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run } from "./server.mjs";

const child = "12345678-1234-4234-8234-123456789abc";
const second = "12345678-1234-4234-8234-123456789def";
const remoteKey = "a".repeat(64);
const root = "/api/jmux/codex-remote";
const local = "/api/jmux/codex-tasks/one";
const remote = root + "/atlas/one";
const nested = parent => parent === local ? "/api/jmux/codex-tasks/" + child : root + "/atlas/" + remoteKey;
const calls = [], writes = [], reads = [], sockets = [];
let mode = "", finish;
const message = (type, id, data) => ({ type, id, turnId: "turn", ...data });
const mainMessages = [
  message("userMessage", "reply", { content: [{
    text: '<send_user_message_question_reply>[{"question":"请选择","answer":"选项甲"}]</send_user_message_question_reply>',
  }] }),
  message("fileChange", "change", { changes: [{ path: "src/a.ts", kind: "update", diff: "+new code" }] }),
  message("collabAgentToolCall", "agent", {
    agentTool: "spawnAgent", agentPath: "布局检查", receiverThreadIds: [child, child, "../outside", "-".repeat(36)],
    agentsStates: { [child]: { status: "running" } },
  }),
  message("subAgentActivity", "second", {
    agentKind: "task", agentPath: "交互回归", agentThreadId: second,
  }),
];
const childMessages = [
  message("userMessage", "input", { text: "检查键盘弹出后，搜索栏是否仍在可视区域内。" }),
  message("reasoning", "thought", { summary: ["比较不同屏幕方向下的窗口高度。"] }),
  message("commandExecution", "command", {
    command: "npm run test:mobile", commandStatus: "completed", output: "触屏滚动检查通过", exitCode: 0,
  }),
  message("agentMessage", "result", {
    text: "竖屏下已通过。**搜索结果**会随键盘高度调整，筛选条件也会保留。\n\n正在验证横屏切换。",
  }),
];
const tasks = [local, remote, nested(local), nested(remote)].map((base, index) => {
  const isChild = base === nested(local) || base === nested(remote);
  const id = base.split("/").at(-1);
  const title = isChild ? "布局检查" : "移动端体验改进";
  const turn = isChild ? "child-turn" : null;
  return {
    base, isChild, isRemote: base.startsWith(root),
    goal: { threadId: id, objective: isChild ? "检查窄屏布局" : "完成移动端回归", status: "active", timeUsedSeconds: 85 },
    view: {
      id, title, cwd: "/work/atlas", revision: isChild ? 3 : 1,
      attachment: "private-view-" + index,
      status: isChild ? "active" : "idle", activeTurnId: turn, lastStoredTurnId: turn || "parent-turn",
      actions: ["send"], prompts: [], messages: isChild ? childMessages : mainMessages,
      nextCursor: isChild ? "earlier+page/1=" : null,
    },
  };
});
await run(async ({ browser, base, state }) => {
  const p = await browser.newPage({
    locale: "zh-CN", viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true,
  });
  p.setDefaultTimeout(7000);
  const errors = [];
  p.on("pageerror", e => errors.push(e.message));
  await p.routeWebSocket("**/ws", ws => {
    ws.onMessage(raw => {
      const frame = JSON.parse(raw);
      const binding = tasks.find(task => !task.isRemote && task.view.id === frame.threadId);
      assert.equal(frame.type, "task.subscribe");
      assert.equal(frame.attachment, binding.view.attachment);
      sockets.push(frame.threadId);
      ws.send(JSON.stringify({ kind: "task.snapshot", revision: frame.revision, threadId: frame.threadId }));
    });
    ws.send(JSON.stringify({ type: "server_hello", protocolVersion: 2, bootId: "demo" }));
  });
  // 模拟不能及时中止的请求，返回项目后旧结果不得抢占导航。
  await p.addInitScript(() => {
    const request = window.fetch;
    window.fetch = (url, init) => request(url, String(url).includes("/agent?") ? { ...init, signal: undefined } : init);
  });
  const chat = p.locator(".conversation");
  const timeline = chat.locator("main.timeline");
  const editor = chat.locator("#msg");
  const button = name => p.getByRole("button", { name, exact: true });
  const link = name => timeline.locator("button.agent-link").filter({ hasText: name });
  const active = async (title, hash, goal) => {
    await chat.locator("h1").filter({ hasText: title }).waitFor();
    await p.locator(".conversation[data-phase=live]").waitFor();
    assert.equal(new URL(p.url()).hash, hash);
    await chat.locator(".goal-bar").filter({ hasText: goal }).waitFor();
    await chat.locator(".model-summary").filter({ hasText: "gpt-5-mini" }).waitFor();
    for (const name of ["添加文件", "文件", "技能与命令", "展开输入框"]) await button(name).waitFor();
    assert.equal(await p.getByRole("dialog").count(), 0);
  };
  const capture = async name => {
    assert(await chat.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
    if (!process.env.JMUX_PREVIEW_DIR) return;
    await mkdir(process.env.JMUX_PREVIEW_DIR, { recursive: true });
    await p.evaluate(async () => { await document.fonts.ready; document.activeElement?.blur(); });
    await p.screenshot({
      path: join(process.env.JMUX_PREVIEW_DIR, "agent-" + name + ".png"),
      animations: "disabled",
    });
  };
  const send = async (path, text) => {
    await editor.fill(text);
    await chat.locator("#send").click();
    await p.waitForFunction(() => document.querySelector("#msg")?.value === "");
    assert.deepEqual(writes.at(-1), { path, text });
  };
  for (const parent of [local, remote]) {
    const isLocal = parent === local;
    const name = isLocal ? "local" : "remote";
    const hash = isLocal ? "#/codex-task/one" : "#/codex-remote/atlas/one";
    const childHash = isLocal ? "#/codex-task/" + child : "#/codex-remote/atlas/" + remoteKey;
    const wsBefore = sockets.length;
    await p.goto(base + "/?scope=" + name + hash);
    await active("移动端体验改进", hash, "完成移动端回归");
    assert.equal(await chat.locator("#interrupt").count(), 0);
    await timeline.getByText("回答：选项甲", { exact: false }).waitFor();
    assert(!(await timeline.innerText()).includes("<send_user_message_question_reply>"));
    await timeline.getByText("文件变更", { exact: true }).click();
    assert.match(await timeline.locator(".tool-output").first().innerText(), /\+new code/);
    await send(parent, "先检查窄屏");
    const draft = name + " 父会话草稿";
    await editor.fill(draft);
    for (const summary of await timeline.getByText("子智能体", { exact: true }).all()) await summary.click();
    assert.equal(await timeline.locator("button.agent-link").count(), 2);
    assert.equal(await timeline.locator("a.agent-link").count(), 0);
    await capture(name + "-parent");
    const start = calls.length;
    const open = link("布局检查");
    for (mode of ["denied", "invalid"]) {
      const response = p.waitForResponse(r => r.url().includes(parent + "/agent?"));
      await open.click();
      await response;
      await timeline.getByRole("alert").waitFor();
      assert.equal(new URL(p.url()).hash, hash);
      assert.equal(await editor.inputValue(), draft);
      assert(!(await timeline.innerText()).includes("private"));
    }
    mode = "";
    await open.evaluate(b => { b.click(); b.click(); });
    await active("布局检查", childHash, "检查窄屏布局");
    assert.deepEqual(calls.slice(start), Array(3).fill({ parent, child }));
    assert.equal(await editor.inputValue(), "");
    await chat.locator("#interrupt").waitFor();
    assert.equal(await timeline.getByText("文件变更").count(), 0);
    assert.equal(reads.filter(path => path === nested(parent)).length, 0);
    await button("更早消息").waitFor();
    await capture(name);
    await button("更早消息").evaluate(b => { b.click(); b.click(); });
    await timeline.getByText("最早的检查记录", { exact: true }).waitFor();
    assert.equal(await button("更早消息").count(), 0);
    assert.equal(reads.filter(path => path === nested(parent)).length, 1);
    await button("编辑").click();
    await p.locator(".goal-editor textarea").fill("补充横屏切换检查");
    await button("保存目标").click();
    await chat.locator(".goal-bar").filter({ hasText: "补充横屏切换检查" }).waitFor();
    await send(nested(parent), "请补充横屏检查");
    await editor.fill("子会话自己的草稿");
    await button(isLocal ? "返回" : "返回父会话").click();
    await active("移动端体验改进", hash, "完成移动端回归");
    assert.equal(await editor.inputValue(), draft);
    assert.equal(await chat.locator("#interrupt").count(), 0);
    assert.equal(await timeline.getByText("最早的检查记录").count(), 0);
    assert.deepEqual(sockets.slice(wsBefore), isLocal ? ["one", child, "one"] : []);

    // 第二种入口使用相同的父视图校验，迟到后不能离开列表。
    mode = "late";
    await timeline.getByText("子智能体", { exact: true }).last().click();
    const pending = p.waitForResponse(r => r.url().includes(parent + "/agent?child=" + second));
    await link("交互回归").click();
    for (let i = 0; !finish && i < 120; i++) await p.waitForTimeout(20);
    assert(finish);
    await button(isLocal ? "返回" : "返回会话列表").click();
    await p.locator(".screen.codex:not([hidden])").waitFor();
    finish();
    finish = undefined;
    await pending;
    await p.waitForTimeout(100);
    assert.equal(new URL(p.url()).hash, "#/codex");
    mode = "";
  }
  assert(!state.requests.some(url => url.includes("private-view")));
  assert(!state.requests.some(url => url.includes("/codex-tasks/" + remoteKey) || url.includes("/atlas/" + child)));
  assert.deepEqual(errors, []);
  console.log("文件差异、本地和远程子会话目标、历史、发送、状态、返回草稿及错误隔离通过");
}, (path, req, res, state) => {
  if (path.endsWith("/capabilities")) return {
    protocolVersion: 2, assetRevision: state.revision, bootId: "demo", platform: "windows",
    capabilities: {
      contractVersion: 1, taskRead: true, taskWrite: true, codexControl: true,
      taskModels: true, taskGoal: true, remoteCodex: true, fileRead: true, upload: true,
    },
  };
  if (path === root) return { workspaces: [{
    id: "atlas", label: "atlas-web", host: "dev-linux", writable: true, available: true, conversation: true,
  }] };
  if (path === root + "/atlas") return { threads: [], hasMore: false };
  if (path === "/api/jmux/codex-tasks" || path === "/api/jmux/codex-tasks/catalog") return { tasks: [] };
  const task = tasks.find(task => path === task.base || path.startsWith(task.base + "/"));
  if (!task) return;
  const { base, isChild, isRemote, view, goal } = task;
  const suffix = path.slice(base.length);
  if (req.method === "GET") {
    if (!suffix && !isRemote) return view;
    assert.equal(req.headers["x-jmux-view"], view.attachment);
    const params = new URL(req.url, "http://localhost").searchParams;
    if (suffix === "/goal") return { goal };
    if (suffix === "/models") return { currentModel: "gpt-5-mini", currentEffort: "medium", models: [] };
    if (suffix === "/history") {
      assert(isChild);
      assert.equal(params.get("cursor"), view.nextCursor);
      reads.push(base);
      return { messages: [message("agentMessage", "before", { text: "最早的检查记录" })], nextCursor: null };
    }
    assert.equal(suffix, "/agent");
    assert(!isChild);
    const requested = params.get("child");
    calls.push({ parent: base, child: requested });
    if (mode === "late") {
      assert.equal(requested, second);
      finish = () => res.end(JSON.stringify({ id: isRemote ? "b".repeat(64) : second }));
      return false;
    }
    assert.equal(requested, child);
    if (mode === "denied") {
      res.writeHead(403).end("private");
      return false;
    }
    if (mode === "invalid") return { id: isRemote ? "A".repeat(64) : second };
    return { id: isRemote ? remoteKey : child };
  }
  if (suffix === "/release") return {};
  assert.equal(req.method, "POST");
  let raw = "";
  req.setEncoding("utf8");
  req.on("data", chunk => { raw += chunk; });
  req.on("end", () => {
    const body = JSON.parse(raw);
    if (suffix === "/control") {
      assert(isRemote);
      assert(["attach", "refresh", "release"].includes(body.action));
      if (body.action !== "attach") assert.equal(body.attachment, view.attachment);
      res.end(JSON.stringify(body.action === "release" ? { ok: true } : { view }));
      return;
    }
    assert.equal(body.attachment, view.attachment);
    assert.equal(body.expectedTurnId, view.activeTurnId);
    assert.equal(body.lastStoredTurnId, view.lastStoredTurnId);
    if (isRemote) assert.equal(body.revision, view.revision);
    if (suffix === "/commands") {
      assert(isChild);
      assert.equal(body.command, "goal");
      goal.objective = body.objective;
      res.end(JSON.stringify({ result: { goal } }));
      return;
    }
    assert.equal(suffix, "/messages");
    writes.push({ path: base, text: body.text });
    res.writeHead(204).end();
  });
  return false;
});
