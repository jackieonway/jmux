import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run } from "./server.mjs";

const remote = "/api/jmux/codex-remote",
  local = "/api/jmux/codex-tasks";
const a = "甲 区",
  pathA = remote + "/" + encodeURIComponent(a);
const summary = remote + "/summary/",
  summaryA = summary + encodeURIComponent(a),
  parked = [];
let resumeSummary;
const id = "same",
  workspaces = [
    { id: a, label: "应用", host: "alpha", available: true },
    { id: "b", label: "应用", host: "beta", available: true },
    { id: "offline", label: "离线", host: "beta", available: false },
  ];
let enabled,
  online = true,
  directory = workspaces,
  mode = "",
  revision = 1,
  release,
  resumeList;
const thread = (title) => ({
  id,
  title,
  status: "active",
  updatedAt: 1780212300,
});
const button = (p, name) => p.getByRole("button", { name, exact: true });
const text = (p, name) => p.getByText(name, { exact: true });
const project = (p, host, name = "应用") =>
  p
    .locator(".project.remote-project")
    .filter({
      has: p.locator(".project-toggle .project-name").filter({ hasText: name }),
    })
    .filter({
      has: p.locator(".project-toggle .project-host").filter({ hasText: host }),
    });
const toggle = async (row, expand = true) => {
  const control = row.locator(".project-toggle");
  const expected = String(expand);
  if ((await control.getAttribute("aria-expanded")) !== expected)
    await control.click();
  assert.equal(await control.getAttribute("aria-expanded"), expected);
};
const wait = async (check) => {
  for (let i = 0; i < 200 && !check(); i++)
    await new Promise((resolve) => setTimeout(resolve, 10));
  assert(check());
};
const tiny = async (p) => {
  assert(
    await p
      .locator(".screen.codex")
      .evaluate((el) => el.scrollWidth <= el.clientWidth),
  );
  assert(
    await p
      .locator(".project, .project-toggle, .remote-detail")
      .evaluateAll((items) =>
        items.every((el) => el.scrollWidth <= el.clientWidth),
      ),
  );
};
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 320, height: 740 },
      hasTouch: true,
    });
    p.setDefaultTimeout(5500);
    await p.clock.install();
    await p.addInitScript(
      ([url, detail, summary]) => {
        const fetch = window.fetch;
        // 即使底层请求未能及时中止，切换后的页面也不能出现旧工作区的消息。
        window.fetch = (path, init) =>
          fetch(
            path,
            path === url || path === detail || path === summary
              ? { ...init, signal: undefined }
              : init,
          );
      },
      [pathA, pathA + "/" + id, summaryA],
    );
    const alpha = project(p, "alpha");
    const beta = project(p, "beta");
    const offline = project(p, "beta", "离线");
    const localRows = p.locator(".project:not(.remote-project)");
    const localApp = localRows.filter({
      has: p.locator(".project-name").filter({ hasText: "应用" }),
    });
    const detail = p.locator(".remote-detail");
    const back = button(p, "返回会话列表");
    const search = p.getByRole("searchbox");
    const go = async () => {
      await p.goto(base + "/?case=" + state.requests.length + "#/codex");
    };
    for (enabled of [undefined, false, "true"]) {
      await go();
      await text(p, "本地甲").waitFor();
      assert.equal(
        await p
          .locator(".remote-project,.project-source,.codex select")
          .count(),
        0,
      );
    }
    assert(!state.requests.some((url) => url.startsWith(remote)));
    enabled = true;
    await go();
    await alpha.waitFor();
    await beta.waitFor();
    await offline.waitFor();
    await localApp.waitFor();
    await button(p, "全部 2").waitFor();
    assert.equal(await p.locator(".project").count(), 5);
    assert.equal(
      await p.locator('.project-toggle[aria-expanded="false"]').count(),
      5,
    );
    assert.equal(await p.locator(".project-host").count(), 3);
    assert.equal(await p.locator(".project-folder").count(), 5);
    assert.equal(await localRows.locator(".project-globe").count(), 0);
    assert.equal(await p.locator(".remote-project .project-globe").count(), 3);
    assert.equal(await localApp.locator('.project-activity[data-state="run"]').count(), 1);
    await search.fill("alpha");
    assert.equal(await p.locator(".project").count(), 1);
    await alpha.waitFor();
    await search.fill("");
    assert.equal(
      await p.locator(".task-card,.project-source,.codex select").count(),
      0,
    );
    assert.equal(await button(p, "本地").count(), 0);
    assert.equal(await button(p, "远程").count(), 0);
    assert.equal(await search.count(), 1);
    await p.clock.fastForward(10000);
    assert(!state.requests.some((url) => url.startsWith(remote + "/")));
    await tiny(p);
    await toggle(localApp);
    await text(p, "本地甲").waitFor();
    assert.equal(await localApp.locator(".project-host").count(), 0);
    assert(!state.requests.some((url) => url.startsWith(remote + "/")));
    await toggle(alpha);
    await text(p, "远程甲").waitFor();
    await text(p, "仅展示最近的会话。").waitFor();
    assert(!state.requests.some((url) => url.startsWith(remote + "/b")));
    assert.equal(await alpha.locator(".session-more").count(), 0);
    assert.equal(await search.count(), 1);
    await button(p, "全部 3").waitFor();
    await search.fill("甲");
    await button(p, "运行中 2").click();
    assert.equal(await p.locator(".task-card").count(), 2);
    await text(p, "本地甲").waitFor();
    await text(p, "远程甲").waitFor();
    await search.fill("远程甲");
    await button(p, "运行中 1").waitFor();
    assert.equal(await p.locator(".task-card").count(), 1);
    await search.fill("");
    await button(p, "全部 3").click();
    await toggle(alpha, false);
    assert.equal(await alpha.locator(".task-card").count(), 0);
    await toggle(alpha);
    await text(p, "远程甲").waitFor();
    await alpha.locator(".task-card").click();
    await detail.getByText("仅展示最近的消息。").waitFor();
    await detail.getByText("问题", { exact: true }).waitFor();
    assert(
      (await p.locator(".scope-label .project-host").innerText()).includes(
        "alpha",
      ),
    );
    await detail.locator(".reply .markdown strong").filter({ hasText: "回答 1" }).waitFor();
    assert(!state.requests.includes("/private"));
    assert.equal(
      await detail
        .locator("a,img,script,textarea,input,#send,#msg,#interrupt")
        .count(),
      0,
    );
    for (const name of ["打开终端", "新建 Codex 任务", "更多操作", "接入控制"])
      assert.equal(await button(detail, name).count(), 0);
    assert(!new URL(p.url()).hash.includes("codex-task"));
    await tiny(p);
    revision = 2;
    await button(p, "刷新").click();
    await p.getByText(/回答 2/).waitFor();
    await back.click();
    await alpha.waitFor();
    await toggle(alpha);
    await text(p, "远程甲").waitFor();
    assert.equal(await detail.count(), 0);

    // 同 ID 会话切换主机，旧详情即使在新详情后返回也不得串入。
    mode = "delay";
    const late = p.waitForResponse((r) => r.url().endsWith(pathA + "/" + id));
    await alpha.locator(".task-card").click();
    await wait(() => !!release);
    mode = "";
    await back.click();
    await toggle(beta);
    await beta.locator(".task-card").click();
    await detail.getByText("乙的回答").waitFor();
    assert(
      (await p.locator(".scope-label .project-host").innerText()).includes(
        "beta",
      ),
    );
    release();
    await late;
    await p.waitForTimeout(80);
    assert.equal(await text(p, "甲的旧消息").count(), 0);
    await detail.getByText("乙的回答").waitFor();
    await back.click();
    await toggle(offline);
    await text(offline, "此主机未连接，请在连接恢复后刷新。").waitFor();
    assert(!state.requests.some((url) => url.includes("/offline")));
    const start = state.requests.length;
    await button(p, "已归档").click();
    await p.locator(".archive-summary").waitFor();
    assert.equal(await p.locator(".remote-project,.project-host").count(), 0);
    await p.clock.fastForward(9000);
    assert(!state.requests.slice(start).some((url) => url.startsWith(remote)));

    // 未完成的工作区在收起后不能再显示卡片，也不能遮挡其他项目。
    mode = "hold";
    await go();
    await toggle(alpha);
    await wait(() => !!resumeList);
    await toggle(alpha, false);
    await toggle(beta);
    await text(p, "远程乙").waitFor();
    const lateList = p.waitForResponse((r) => r.url().endsWith(pathA));
    resumeList();
    await lateList;
    await p.waitForTimeout(80);
    assert.equal(await alpha.locator(".task-card").count(), 0);
    await text(p, "远程乙").waitFor();

    mode = "error";
    await go();
    await toggle(alpha);
    await button(alpha, "重试").waitFor();
    assert(!(await p.locator("body").innerText()).includes("private"));
    await toggle(localApp);
    await text(p, "本地甲").waitFor();
    mode = "empty";
    await button(alpha, "重试").click();
    await alpha.getByText(/暂无会话/).waitFor();
    mode = "malformed";
    await go();
    await toggle(alpha);
    await button(alpha, "重试").waitFor();
    assert.equal(await alpha.locator(".task-card").count(), 0);
    mode = "";
    directory = [];
    await go();
    await localApp.waitFor();
    assert.equal(await p.locator(".remote-project").count(), 0);
    await toggle(localApp);
    await text(p, "本地甲").waitFor();
    directory = [{ ...workspaces[0], label: "部署服务".repeat(22), host: "dev-team-".repeat(4) }];
    await p.emulateMedia({ colorScheme: "dark" });
    await go();
    await p.locator(".project-globe").waitFor();
    await tiny(p);
    const hostWidth = await p.locator(".project-host").evaluate(el => el.clientWidth);
    assert(hostWidth > 0);
    // 新服务按不透明主机标识汇总。甲有两个项目，丙和甲同名但不共享授权。
    await p.emulateMedia({ colorScheme: "light" });
    directory = [
      { ...workspaces[0], hostKey: "one" },
      { ...workspaces[0], id: "docs", label: "文档", hostKey: "one" },
      { ...workspaces[1], hostKey: "two" },
      { ...workspaces[0], id: "gamma", label: "数据", hostKey: "three" },
    ];
    const docs = project(p, "alpha", "文档");
    const gamma = project(p, "alpha", "数据");
    const count = (row, value) => row.locator(".project-summary").filter({ hasText: value }).waitFor();
    const summaries = () => state.requests.filter(url => url.startsWith(summary));
    const mark = state.requests.length;
    mode = "gate";
    await go();
    await wait(() => parked.length === 2);
    await p.waitForTimeout(60);
    assert.deepEqual(summaries().sort(), [summaryA, summary + "b"].sort());
    mode = "";
    for (const finish of parked) finish();
    await count(gamma, /^0$/);
    await count(alpha, /^1$/);
    await count(beta, /^1[+]$/);
    await count(docs, /^2$/);
    await button(p, "全部 6").waitFor();
    await button(p, "运行中 2").waitFor();
    await button(p, "等待输入 1").waitFor();
    await alpha.locator('.project-activity[data-state="run"]').waitFor();
    await beta.locator('.project-activity[data-state="wait"]').waitFor();
    assert.equal(await p.locator(".task-card").count(), 0);
    assert.equal(summaries().length, 3);
    await tiny(p);
    if (process.env.JMUX_PREVIEW_DIR) {
      await mkdir(process.env.JMUX_PREVIEW_DIR, { recursive: true });
      await p.setViewportSize({ width: 393, height: 852 });
      await p.evaluate(() => document.fonts.ready.then(() => {}));
      await p.screenshot({
        path: join(process.env.JMUX_PREVIEW_DIR, "remote-05-projects.png"),
        animations: "disabled",
      });
      await p.setViewportSize({ width: 320, height: 740 });
    }
    await button(p, "等待输入 1").click();
    assert.equal(await p.locator(".project").count(), 1);
    await beta.waitFor();
    await button(p, "全部 6").click();
    await toggle(alpha);
    await text(alpha, "汇总甲").waitFor();
    assert(!state.requests.slice(mark).includes(pathA));
    await toggle(alpha, false);
    mode = "done";
    await p.clock.fastForward(12100);
    await button(p, "运行中 1").waitFor();
    await button(p, "就绪 4").waitFor();
    assert.equal(await alpha.locator(".project-activity").count(), 0);
    await wait(() => summaries().length >= 6);
    const hidden = (value) => p.evaluate(h => {
      Object.defineProperty(document, "hidden", { configurable: true, value: h });
      document.dispatchEvent(new Event("visibilitychange"));
    }, value);
    await hidden(true);
    const paused = summaries().length;
    await p.clock.fastForward(25500);
    assert.equal(summaries().length, paused);
    mode = "lost";
    await hidden(false);
    await count(alpha, "未知");
    await count(docs, "未知");
    await button(p, "全部 3").waitFor();
    await beta.locator('.project-activity[data-state="wait"]').waitFor();
    await toggle(alpha);
    mode = "missing";
    await button(alpha, "重试").click();
    await text(alpha, "汇总甲").waitFor();
    await count(docs, "未知");
    await button(p, "全部 4").waitFor();

    // 同一工作区旧批次的结果迟到，不得覆盖手动刷新后的快照。
    mode = "late-summary";
    await button(p, "刷新").click();
    await wait(() => !!resumeSummary);
    mode = "new-summary";
    await button(p, "刷新").click();
    await text(alpha, "最新的甲").waitFor();
    const delayed = p.waitForResponse(r => r.url().endsWith(summaryA));
    resumeSummary();
    await delayed;
    await p.waitForTimeout(80);
    await text(alpha, "最新的甲").waitFor();
    assert.equal(await text(p, "过期的甲").count(), 0);
    mode = "wrong-host";
    await p.clock.fastForward(12100);
    await count(alpha, "未知");
    assert.equal(await alpha.locator(".task-card").count(), 0);
    await count(beta, /^1[+]$/);
    await button(p, "已归档").click();
    await p.locator(".archive-summary").waitFor();
    const archived = summaries().length;
    await p.clock.fastForward(25000);
    assert.equal(summaries().length, archived);
    assert.equal(await p.locator(".remote-project").count(), 0);
    mode = "";
    directory = workspaces;
    await p.close();

    online = false;
    const en = await browser.newPage({
      locale: "en-US",
      viewport: { width: 320, height: 740 },
    });
    en.setDefaultTimeout(5500);
    await en.goto(base + "/#/codex");
    const english = project(en, "beta");
    await toggle(english);
    await english.locator(".task-card").click();
    await en
      .locator(".scope-label .project-host")
      .filter({ hasText: "beta" })
      .waitFor();
    await text(en, "乙的回答").waitFor();
    await tiny(en);
    await button(en, "Back to sessions").click();
    await toggle(english);
    await text(en, "远程乙").waitFor();
    assert.deepEqual(state.writes, []);
    assert(
      !state.requests.some(
        (url) =>
          url.startsWith(local + "/") && !url.startsWith(local + "/catalog"),
      ),
    );
    console.log(
      "项目首屏汇总、状态轮询、范围隔离、失联缺项、迟到响应、旧服务兼容、共同筛选、只读 Markdown、归档隔离及中英文窄屏通过",
    );
  },
  (url, req, res, state) => {
    if (url.endsWith("/capabilities"))
      return {
        assetRevision: state.revision,
        platform: "windows",
        bootId: "fixture",
        protocolVersion: 2,
        providers: { codex: { available: true, kinds: ["terminal", "codex"] } },
        capabilities: {
          contractVersion: 1,
          taskRead: true,
          codexControl: online,
          taskWrite: true,
          taskArchive: true,
          terminalWrite: true,
          remoteCodex: enabled,
        },
      };
    if (url === local)
      return {
        tasks: [
          { id, title: "本地甲", cwd: "D:\\工作 甲\\应用", status: "active" },
        ],
      };
    if (url === local + "/catalog" && req.url.includes("archived=true"))
      return {
        tasks: [
          {
            id: "archive",
            title: "本地归档",
            cwd: "C:\\归档",
            status: "notLoaded",
          },
        ],
      };
    if (url === local + "/catalog")
      return {
        tasks: [
          {
            id: "two",
            title: "本地乙",
            cwd: "C:\\工作 乙",
            status: "notLoaded",
          },
        ],
      };
    if (!url.startsWith(remote)) return;
    assert.equal(req.method, "GET");
    assert.equal(req.headers["x-jmux-view"], undefined);
    if (url === remote) return { workspaces: directory };
    if (url.startsWith(summary)) {
      assert([summaryA, summary + "b", summary + "gamma"].includes(url));
      const idle = (name, id) => ({ ...thread(name), id, status: "idle" });
      const beta = { id: "b", threads: [{ ...thread("汇总乙"), status: "waiting" }], hasMore: true };
      if (url === summaryA && mode === "lost") {
        res.writeHead(503).end("private");
        return false;
      }
      if (url === summaryA && mode === "wrong-host") return { projects: [beta] };
      const title = mode === "late-summary" ? "过期的甲" : mode === "new-summary" ? "最新的甲" : "汇总甲";
      const alpha = {
        id: a,
        threads: [mode === "done" ? idle(title, id) : thread(title)],
        hasMore: false,
      };
      const docs = { id: "docs", threads: [idle("文档甲", id), idle("文档乙", "two")], hasMore: false };
      const projects = url === summary + "b" ? [beta]
        : url === summary + "gamma" ? [{ id: "gamma", threads: [], hasMore: false }]
        : mode === "missing" ? [alpha] : [alpha, docs];
      const finish = () => res.end(JSON.stringify({ projects }));
      if (mode === "gate") {
        parked.push(finish);
        return false;
      }
      if (mode === "late-summary" && url === summaryA) {
        resumeSummary = finish;
        return false;
      }
      return { projects };
    }
    if (mode === "hold" && url === pathA) {
      resumeList = () =>
        res.end(
          JSON.stringify({ threads: [thread("远程甲")], hasMore: false }),
        );
      return false;
    }
    if (url === pathA) {
      if (mode === "error") {
        res.writeHead(503).end("private");
        return false;
      }
      if (mode === "malformed")
        return { threads: [{ ...thread("无效"), id: ".." }], hasMore: false };
      return {
        threads: mode === "empty" ? [] : [thread("远程甲")],
        hasMore: mode !== "empty",
      };
    }
    if (url === pathA + "/" + id) {
      if (mode === "delay") {
        release = () =>
          res.end(
            JSON.stringify({
              messages: [{ role: "assistant", text: "甲的旧消息" }],
              hasMore: false,
            }),
          );
        return false;
      }
      return {
        messages: [
          { role: "user", text: "问题" },
          {
            role: "assistant",
            text:
              "**回答 " + revision + "**\n\n![图片](/private) <img src='/private'> " + "x".repeat(1500),
          },
        ],
        hasMore: true,
      };
    }
    if (url === remote + "/b")
      return { threads: [thread("远程乙")], hasMore: false };
    if (url === remote + "/b/" + id)
      return {
        messages: [{ role: "assistant", text: "乙的回答" }],
        hasMore: false,
      };
    assert.fail("不应访问未选择的远程资源");
  },
);
