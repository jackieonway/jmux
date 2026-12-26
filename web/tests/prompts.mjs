import { run } from "./server.mjs";
import assert from "node:assert/strict";
const choice = {
  kind: "approval",
  token: "request",
  choices: ["decline"],
  description: "test",
};
const options = [{ label: "A" }, { label: "B" }];
let asyncQuestion, asyncReply, windows;
let prompts = [choice],
  revision = 0,
  ws,
  turn = "first",
  auth = true,
  bootId = "demo";
const answers = [];
await run(
  async ({ browser, base }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      isMobile: true,
      hasTouch: true,
      viewport: { width: 390, height: 844 },
    });
    page.setDefaultTimeout(4500);
    const button = (name) => page.getByRole("button", { name, exact: true });
    const live = () => page.locator("[data-phase=live]").waitFor();
    await page.routeWebSocket("**/ws", (socket) => {
      ws = socket;
      socket.onMessage(() =>
        socket.send(
          JSON.stringify({ kind: "task.snapshot", revision, threadId: "one" }),
        ),
      );
      socket.send(
        JSON.stringify({ type: "server_hello", bootId, protocolVersion: 2 }),
      );
    });
    const update = async (next, kind = "task.prompt.created") => {
      prompts = next;
      ws.send(JSON.stringify({ kind, revision: ++revision, threadId: "one" }));
      await page.locator("[data-phase=sync]").waitFor();
      if (auth) await live();
    };
    const open = async () => {
      await page.locator(".pending").click();
      await page.locator("dialog").waitFor();
    };
    const gone = () => page.locator("dialog").waitFor({ state: "detached" });
    await page.goto(base + "/#/codex-task/one");
    await live();
    await open();
    assert.equal(await button("同意").count(), 0);
    await button("关闭").click();
    await gone();
    assert.equal(answers.length, 0);
    await open();
    await update([], "task.prompt.resolved");
    await gone();
    assert.equal(answers.length, 0);
    await update([choice]);
    await open();
    await button("拒绝").evaluate((el) => {
      el.click();
      el.click();
    });
    await page.getByText(/已受理/).waitFor();
    assert(await button("拒绝").isDisabled());
    assert.deepEqual(answers, ["decline"]);
    await update([], "task.prompt.submitted");
    await gone();
    const form = {
      token: "form",
      kind: "questions",
      questions: [
        { id: "q", question: "one", options },
        { id: "m", question: "multiple", options, multiSelect: true },
        { id: "f", question: "custom", options, isOther: true },
      ],
    };
    await update([form]);
    await page.locator("dialog:modal").waitFor();
    await page.getByText("A", { exact: true }).first().tap();
    assert(await page.getByRole("radio").first().isChecked());
    const check = page.getByRole("checkbox");
    await check.last().check();
    await check.first().check();
    const custom = page.getByRole("textbox", { name: "custom" });
    await custom.tap();
    await page.keyboard.insertText("自己输入");
    await update([form, { ...choice, token: "alongside" }]);
    assert.equal(await custom.inputValue(), "自己输入");
    await page.setViewportSize({ width: 390, height: 420 });
    await button("提交回答").tap();
    await page.getByText(/已受理/).waitFor();
    assert.deepEqual(answers[1], { q: "A", m: ["B", "A"], f: "自己输入" });
    turn = "next";
    await update([], "task.turn.started");
    await gone();
    await update([{ ...choice, token: "old" }]);
    await open();
    turn = "third";
    await update([], "task.turn.started");
    await gone();
    await page.fill("#msg", "未发送的草稿");
    asyncQuestion = {
      token: "async:turn:item", kind: "questions",
      questions: [{ id: "0", question: "选一个", options, isOther: true },
                  { id: "1", question: "补充说明", isOther: true }],
    };
    await update([], "task.item.completed");
    await page.locator("dialog:modal").waitFor();
    await page.getByRole("radio").last().check();
    await page.getByRole("textbox", { name: "补充说明" }).fill("中文回答");
    await Promise.all([
      page.waitForResponse(r=>r.url().endsWith("/messages")),
      button("提交回答").click(),
    ]);
    assert.equal(asyncReply.expectedTurnId, turn);
    assert.equal(asyncReply.questionToken, asyncQuestion.token);
    assert.deepEqual(JSON.parse(asyncReply.text.split("\n")[1]), [
      {question:"选一个",answer:"B"},{question:"补充说明",answer:"中文回答"},
    ]);
    asyncQuestion = undefined;
    await update([], "task.item.completed");
    await gone();
    assert.equal(await page.inputValue("#msg"), "未发送的草稿");
    console.log("异步提问弹出、选项和自定义输入、保留草稿通过");
    await update([choice]);
    await open();
    bootId = "restarted";
    await ws.close();
    await page.locator("[data-phase=changed]").waitFor();
    assert(await button("拒绝").isDisabled());
    await button("关闭").click();
    await gone();
    const confirmation = page.waitForEvent("dialog");
    const click = button("重新加载").click();
    const dialog = await confirmation;
    assert.match(dialog.message(), /未发送的草稿/);
    await dialog.dismiss();
    await click;
    assert.equal(await page.inputValue("#msg"), "未发送的草稿");
    bootId = "demo";
    windows = {taskWrite:true, approval:false};
    await page.reload();
    await live();
    await open();
    assert(await button("拒绝").isDisabled());
    await button("关闭").click();
    await gone();
    windows = {taskWrite:false, approval:true};
    await page.reload();
    await live();
    await open();
    assert(await button("拒绝").isEnabled());
    await button("关闭").click();
    await gone();
    asyncQuestion = { token:"async:third:readonly",kind:"questions", questions:[{id:"0",question:"只读问题"}] };
    await update([], "task.item.completed");
    await page.locator("dialog:modal").waitFor();
    assert(await button("提交回答").isDisabled());
    await button("关闭").click();
    await gone();
    asyncQuestion = undefined;
    windows = undefined;
    prompts = [choice];
    await page.reload();
    await live();
    await open();
    auth = false;
    prompts = [];
    ws.send(
      JSON.stringify({
        kind: "task.prompt.resolved",
        revision: ++revision,
        threadId: "one",
      }),
    );
    await page.locator("#pair-go").waitFor();
    assert.equal(await page.locator(".pending").count(), 0);
    assert.equal(answers.length, 2);
    auth = true;
    await page.reload();
    await page.goto(base + "/#/session/shared");
    await page.getByText(/回原终端/).waitFor();
    assert.equal(await page.locator(".approval,input,textarea").count(), 0);
    console.log(
      "关闭、外端抢答、双击、单选、显式多选夹具、自定义、换轮、重启、撤销和共享只读通过",
    );
  },
  (path, req, res, state) => {
    if (path.endsWith("auth/status")) return { isAuthenticated: auth };
    if (path.endsWith("/capabilities"))
      return {
        assetRevision: state.revision,
        bootId: "demo",
        protocolVersion: 2,
        platform: windows && "windows",
        capabilities: windows ? {contractVersion:1,codexControl:true,taskRead:true,taskGoal:true,...windows} : { approval: true, taskWrite: true },
      };
    if (path.endsWith("/one")) {
      if (!auth) {
        res.writeHead(401).end();
        return false;
      }
      return {
        id: "one",
        revision,
        attachment: "bound",
        prompts,
        messages: [],
        asyncQuestion,
        actions: ["send"],
        activeTurnId: turn,
        lastStoredTurnId: turn,
        status: "active",
      };
    }
    if (path.endsWith("/detail"))
      return {
        session: {
          id: "shared",
          provider: "claude",
          tmux: {},
          generation: {},
          pendingPrompt: { multiSelect: true },
        },
        messages: [],
      };
    if (path.endsWith("/messages")) {
      let body = "";
      req.on("data", x => (body += x));
      req.on("end", () => {
        asyncReply = JSON.parse(body);
        res.writeHead(204).end();
      });
      return false;
    }
    if (path.includes("/prompts/")) {
      let body = "";
      req.on("data", (x) => (body += x));
      req.on("end", () => {
        const data = JSON.parse(body);
        assert.equal(data.attachment, "bound");
        assert.equal(data.expectedTurnId, turn);
        assert.equal(data.lastStoredTurnId, turn);
        assert(data.operationId);
        assert.equal(req.headers["x-jmux-boot"], "demo");
        answers.push(data.answer);
        res.writeHead(204).end();
      });
      return false;
    }
    if (path.endsWith("/release")) return {};
  },
);
