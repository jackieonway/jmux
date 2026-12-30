import assert from "node:assert/strict";
import { run, openArchive, leaveArchive } from "./server.mjs";

const path = "/api/jmux/codex-tasks";
const cwd = "D:\\工作 甲";
const saved = { id: "one", title: "项目甲", cwd, status: "notLoaded" };
const loaded = { ...saved, status: "active" };
const external = { ...loaded, externalRunning: true };
const reads = [];
let goalStatus = "active",
  goalDelay = false,
  staleGoal,
  goalReads = 0,
  writable = false,
  commands = [];
const objective = "中文测试目标";
const goal = () =>
  goalStatus
    ? { threadId: "one", status: goalStatus, objective, timeUsedSeconds: 100 }
    : null;
let done = false;
let rows = [],
  polls = 0,
  history = 0,
  delayed,
  release;
const button = (p, name) => p.getByRole("button", { name, exact: true });
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
      hasTouch: true,
    });
    p.setDefaultTimeout(5000);
    await p.clock.install();
    await p.addInitScript((path) => {
      // 令旧请求即使被取消仍返回，核验响应落地前的代次检查。
      const original = window.fetch;
      window.fetch = (url, init) =>
        url === path + "?cursor=late" || url === path + "/one/goal"
          ? original(url, { ...init, signal: undefined })
          : original(url, init);
    }, path);
    await p.routeWebSocket("**/ws", (ws) => {
      ws.onMessage((raw) => {
        const m = JSON.parse(raw);
        assert.equal(m.type, "task.subscribe");
        ws.send(
          JSON.stringify({
            kind: "task.snapshot",
            threadId: m.threadId,
            revision: m.revision,
          }),
        );
      });
      ws.send(
        JSON.stringify({
          type: "server_hello",
          protocolVersion: 2,
          bootId: "fixture",
        }),
      );
    });
    const card = p.locator('.task-card[data-id="one"]');
    const check = async (label) => {
      await card
        .locator(".badge")
        .filter({ hasText: new RegExp("\\s" + label + "$") })
        .waitFor();
      assert.equal(await card.count(), 1);
    };
    const tick = () => p.clock.fastForward(5100);
    const hidden = (value) =>
      p.evaluate((v) => {
        Object.defineProperty(document, "hidden", {
          configurable: true,
          value: v,
        });
        document.dispatchEvent(new Event("visibilitychange"));
      }, value);
    const waitPage = async () => {
      for (let i = 0; i < 150 && !release; i++)
        await new Promise((r) => setTimeout(r, 10));
    };
    await p.goto(base + "/#/codex");
    await p.getByText("按项目 · 未归档").waitFor();
    await check("就绪");
    assert.equal(history, 1);
    const counts = () => p.locator(".chips button").allTextContents();
    assert.deepEqual(await counts(), [
      "全部 2",
      "等待输入 0",
      "运行中 0",
      "就绪 2",
    ]);
    rows = [{ ...saved, goalStatus: "active" }];
    await tick();
    await check("目标进行中");
    await card.getByText("已保存").waitFor();
    await button(p, "运行中 1").click();
    assert.equal(await p.locator(".task-card").count(), 1);
    await button(p, "全部 2").click();
    for (const [status, text] of Object.entries({
      paused: "目标已暂停",
      blocked: "目标受阻",
      complete: "目标已完成",
      usageLimited: "目标额度受限",
      budgetLimited: "目标预算受限",
    })) {
      rows = [{ ...saved, goalStatus: status }];
      await tick();
      await check(text);
      assert(await card.evaluate((el) => el.scrollWidth <= el.clientWidth));
    }
    rows = [{ ...loaded, goalStatus: "active" }];
    await tick();
    await check("运行中");
    await card.getByText("目标进行中").waitFor();
    assert.equal(goalReads, 0, "列表不能逐条请求目标");
    rows = [{ ...loaded, activeFlags: [] }];
    await tick();
    await check("运行中");
    await card.getByText("活动线程").waitFor();
    rows = [{ ...loaded, activeFlags: ["waitingOnApproval"] }];
    await tick();
    await check("等待输入");
    assert.deepEqual(await counts(), [
      "全部 2",
      "等待输入 1",
      "运行中 0",
      "就绪 1",
    ]);
    rows = [{ ...loaded, activeFlags: ["futureFlag"] }];
    await tick();
    await check("运行中");
    rows = [{ ...loaded, status: "mystery" }];
    await tick();
    await check("未知");
    await button(p, "未知 1").click();
    assert.equal(await p.locator(".task-card").count(), 1);
    await button(p, "全部 2").click();
    rows = [{ ...loaded, status: "idle" }];
    await tick();
    await check("就绪");
    assert.equal(history, 1);

    // 活动来源第二页延迟时不重排列表，不发起并行轮询，手动刷新可抢占旧请求。
    delayed = true;
    await tick();
    await waitPage();
    assert(release);
    const before = polls;
    await tick();
    assert.equal(polls, before);
    await check("就绪");
    assert.equal(
      await p.locator(".codex header .badge").textContent(),
      "已连接",
    );
    delayed = false;
    rows = [{ ...external, goalStatus: "paused" }];
    await button(p, "刷新").click();
    await check("外部运行中");
    const late = p.waitForResponse((r) => r.url().endsWith("?cursor=late"));
    release();
    await late;
    await p.waitForTimeout(80);
    await check("外部运行中");
    assert.equal(history, 2);
    assert.equal(await card.getByText("活动线程").count(), 0);
    await card.getByText("已保存").waitFor();
    assert.equal(
      await card
        .locator("..")
        .getByRole("button", { name: "更多操作" })
        .count(),
      0,
    );
    assert.deepEqual(await counts(), [
      "全部 2",
      "等待输入 0",
      "运行中 1",
      "就绪 1",
    ]);

    await card.getByText("目标已暂停").waitFor();
    // 进入详情不会轮询列表，也不允许外部运行信号扩展操作权限。
    await card.click();
    await p.locator('[data-phase="live"]').waitFor();
    await p.getByText("外部运行中 · 只读").waitFor();
    await p.getByText("历史内容").waitFor();
    const bar = p.locator(".goal-bar");
    const target = async (label) => {
      await bar.getByText(label, { exact: false }).waitFor();
      assert.equal(
        await bar.locator(".goal-text").getAttribute("title"),
        objective,
      );
      assert(!(await bar.innerText()).includes("NaN"));
    };
    await target("进行中的目标");
    await p.fill("#msg", "草稿保留");
    await p.press("#msg", "Enter");
    assert(await p.locator("#send").isDisabled());
    assert.equal(await p.inputValue("#msg"), "草稿保留\n");
    assert.equal(
      await p
        .locator(".goal-bar button,.model-summary,.approval,#interrupt")
        .count(),
      0,
    );
    assert.equal(await button(p, "打开终端").count(), 0);
    const away = polls;
    assert.deepEqual(reads, [undefined]);
    const reread = p.waitForResponse((r) => r.url().endsWith("/one"));
    await tick();
    await reread;
    await p.getByText("外部运行中 · 只读").waitFor();
    assert.deepEqual(reads, [undefined, "fixture"]);
    assert(!state.requests.some((r) => /\/models$/.test(r)));
    await hidden(true);
    await p.locator('[data-phase="lost"]').waitFor();
    await tick();
    assert.equal(reads.length, 2);
    await hidden(false);
    await p.locator('[data-phase="live"]').waitFor();
    assert.deepEqual(reads, [undefined, "fixture", undefined]);
    goalStatus = "paused";
    done = true;
    await tick();
    await p.getByText("已保存 · 文本").waitFor();
    assert.deepEqual(reads, [undefined, "fixture", undefined, "fixture"]);
    assert(await p.locator("#send").isDisabled());
    await target("已暂停的目标");
    assert(await button(bar, "继续").isEnabled());
    assert(await button(bar, "编辑").isEnabled());
    await button(p, "确认沿用").click();
    assert(await p.locator("#send").isEnabled());
    await tick();
    assert.equal(reads.length, 4, "外部完成后不再轮询详情");
    assert.equal(polls, away);
    await p.fill("#msg", "/goal");
    await p.getByRole("option", { name: "/goal" }).waitFor();
    await p.fill("#msg", "");
    const refreshGoal = () =>
      p.evaluate(() => window.dispatchEvent(new Event("jmux:goal-changed")));
    goalDelay = true;
    await refreshGoal();
    for (let i = 0; i < 100 && !staleGoal; i++) await p.waitForTimeout(10);
    assert(staleGoal);
    goalDelay = false;
    goalStatus = "blocked";
    await refreshGoal();
    await target("受阻的目标");
    const oldResponse = p.waitForResponse((r) => r.url().endsWith("/goal"));
    staleGoal();
    await oldResponse;
    await p.waitForTimeout(80);
    await target("受阻的目标");
    goalStatus = null;
    await refreshGoal();
    await bar.waitFor({ state: "detached" });
    goalStatus = "active";
    await refreshGoal();
    await target("进行中的目标");
    goalStatus = "failure";
    await refreshGoal();
    await bar.waitFor({ state: "detached" });
    rows = [];
    await button(p, "返回").click();
    await check("就绪");
    assert.equal(history, 2);
    await hidden(true);
    const paused = polls;
    rows = [loaded];
    await tick();
    assert.equal(polls, paused);
    await hidden(false);
    await check("运行中");
    assert.equal(polls, paused + 1);
    rows = null;
    await tick();
    await check("未知");
    await p.getByText("活动列表失败", { exact: false }).waitFor();
    rows = [loaded];
    await p.evaluate(() =>
      window.dispatchEvent(new PageTransitionEvent("pageshow")),
    );
    await check("运行中");
    await openArchive(p);
    await p.getByText("归档会话 · 0 条").waitFor();
    const archived = polls;
    await tick();
    assert.equal(polls, archived);
    rows = [{ ...loaded, activeFlags: ["waitingOnUserInput"] }];
    await leaveArchive(p);
    await check("等待输入");
    assert.equal(history, 2);
    assert(
      !state.requests.some((r) =>
        /\/(prompts|messages|interrupt|terminal|commands|skills|archived)(\?|$)/.test(
          r,
        ),
      ),
    );
    assert.deepEqual(state.writes, [
      path + "/one/release",
      path + "/one/release",
    ]);
    goalStatus = "active";
    writable = true;
    await card.click();
    await target("进行中的目标");
    await p.getByText("已保存 · 文本").waitFor();
    await p.fill("#msg", "/goal");
    await p.getByRole("option", { name: "/goal" }).click();
    const sheet = p.getByRole("dialog", { name: "内置命令" });
    await sheet.getByLabel("目标内容").fill(objective);
    await button(sheet, "设置目标").click();
    await sheet.getByText("目标已设置：" + objective).waitFor();
    await button(sheet, "关闭").click();
    const n = goalReads;
    await button(bar, "暂停").click();
    await target("已暂停的目标");
    assert(goalReads > n, "操作后重新读取原线程目标");
    await button(bar, "继续").click();
    await target("进行中的目标");
    p.once("dialog", (d) => d.accept());
    await button(bar, "删除").click();
    await bar.waitFor({ state: "detached" });
    assert.deepEqual(commands, [
      "goal",
      "goal_pause",
      "goal_resume",
      "goal_delete",
    ]);
    console.log(
      "活动与目标状态、筛选、外部只读和已保存目标修改、陈旧响应、前后台、归档及目标命令回读通过",
    );
  },
  (url, req, res, state) => {
    if (url.endsWith("/capabilities"))
      return {
        assetRevision: state.revision,
        platform: "windows",
        bootId: "fixture",
        protocolVersion: 2,
        capabilities: {
          contractVersion: 1,
          codexControl: true,
          taskRead: true,
          taskWrite: true,
          taskGoal: true,
          taskModels: true,
          taskTerminal: true,
          terminalWrite: true,
          approval: true,
          taskArchive: true,
          upload: true,
        },
      };
    if (url === path) {
      if (req.url.includes("?cursor=late")) {
        release = () => res.end(JSON.stringify({ tasks: [loaded] }));
        return false;
      }
      polls++;
      if (delayed) return { tasks: [loaded], nextCursor: "late" };
      if (!rows) {
        res.writeHead(503).end();
        return false;
      }
      return { tasks: rows };
    }
    if (url === path + "/catalog") {
      if (req.url.includes("archived")) return { tasks: [] };
      history++;
      return { tasks: [loaded, { ...saved, id: "two", title: "项目乙" }] };
    }
    if (url === path + "/one/goal") {
      assert.equal(req.headers["x-jmux-view"], "fixture");
      assert.equal(req.method, "GET");
      goalReads++;
      if (goalStatus === "failure") {
        res.writeHead(503).end();
        return false;
      }
      if (goalDelay) {
        const previous = goal();
        staleGoal = () => res.end(JSON.stringify({ goal: previous }));
        return false;
      }
      return { goal: goal() };
    }
    if (url === path + "/one/commands") {
      assert(writable);
      let raw = "";
      req.on("data", (chunk) => (raw += chunk));
      req.on("end", () => {
        const body = JSON.parse(raw);
        assert.equal(body.attachment, "fixture");
        if (body.command === "goal") assert.equal(body.objective, objective);
        commands.push(body.command);
        goalStatus = {
          goal: "active",
          goal_pause: "paused",
          goal_resume: "active",
          goal_delete: null,
        }[body.command];
        res.end(JSON.stringify({ ok: true, result: { goal: goal() } }));
      });
      return false;
    }
    if (url === path + "/one/models") return { models: [] };
    if (url === path + "/one") {
      reads.push(req.headers["x-jmux-view"]);
      return {
        ...(done ? saved : external),
        attachment: "fixture",
        activeTurnId: null,
        lastStoredTurnId: "old",
        actions: done ? ["send"] : [],
        prompts: [],
        revision: 3,
        messages: [
          { id: "m", turnId: "old", type: "agentMessage", text: "历史内容" },
        ],
      };
    }
    if (url === path + "/one/release") return {};
  },
);
