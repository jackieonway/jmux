import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run, openArchive, leaveArchive } from "./server.mjs";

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
// 三台支持归档的主机和一台仅支持普通汇总的旧主机。不同范围故意复用同一线程标识。
const rich = { available: true, writable: true, conversation: true, archiveRead: true };
const archiveWorkspaces = [
  { ...rich, id: "app-a", host: "alpha", hostKey: "one", label: "应用" },
  { ...rich, id: "root-a", host: "alpha", hostKey: "one", label: "/", extraRoot: true },
  { ...rich, id: "empty", host: "alpha", hostKey: "one", label: "文档" },
  { ...rich, id: "app-b", host: "beta", hostKey: "two", label: "应用" },
  { ...rich, id: "root-b", host: "beta", hostKey: "two", label: "/", extraRoot: true },
  { ...rich, id: "root-c", host: "gamma", hostKey: "three", label: "/", extraRoot: true },
  { ...workspaces[0], id: "old", host: "legacy", hostKey: "four" },
];
const archiveGroups = [];
let finishArchive, finishPage;
const pageRequests = [];
const pageB = remote + "/b/" + id;
const replyB = { id: "latest", turnId: "turn", role: "assistant", text: "乙的回答" };
const oldB = { id: "earlier", turnId: "before", role: "assistant", text: "乙的较早记录" };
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
            path === url || path === detail || path === summary ||
            (typeof path === "string" && path.includes("cursor=b-last")) ||
            (typeof path === "string" && path.endsWith("?archived=true") && path.includes("/summary/"))
              ? { ...init, signal: undefined }
              : init,
          );
      },
      [pathA, pathA + "/" + id, summaryA],
    );
    const alpha = project(p, "alpha");
    const beta = project(p, "beta");
    const offline = project(p, "beta", "离线");
    const disconnected = p.getByText(/此主机未连接，正在自动重连。/).first();
    const failure = p.getByText(/远程内容加载失败，正在自动重试。/).first();
    const retry = p.getByRole("button", { name: /重试/ }).first();
    const localRows = p.locator(".project:visible:not(.remote-project)");
    const localApp = localRows.filter({
      has: p.locator(".project-name").filter({ hasText: "应用" }),
    });
    const detail = p.locator(".remote-detail");
    const shot = async name => {
      if (!process.env.JMUX_PREVIEW_DIR) return;
      await mkdir(process.env.JMUX_PREVIEW_DIR, { recursive: true });
      await p.setViewportSize({ width: 393, height: 852 });
      await p.evaluate(async () => { await document.fonts.ready; document.activeElement?.blur(); });
      await p.screenshot({
        path: join(process.env.JMUX_PREVIEW_DIR, "remote-" + name + ".png"),
        animations: "disabled",
      });
      await p.setViewportSize({ width: 320, height: 740 });
    };
    const more = button(detail, "更早消息");
    const twice = locator => locator.evaluate(b => { b.click(); b.click(); });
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
    await disconnected.waitFor();
    assert.equal(await offline.count(), 0);
    await localApp.waitFor();
    // 没有 hostKey 的旧服务也要先读取可用项目，已确认有会话才显示。
    await button(p, "全部 4").waitFor();
    assert.equal(await p.locator(".project").count(), 4);
    assert.equal(await p.locator('.project-toggle[aria-expanded="false"]').count(), 4);
    assert.equal(await p.locator(".project .project-host").count(), 2);
    assert.equal(await p.locator(".project-folder").count(), 4);
    assert.equal(await localRows.locator(".project-globe").count(), 0);
    assert.equal(await p.locator(".remote-project .project-globe").count(), 2);
    assert(state.requests.includes(pathA));
    assert(state.requests.includes(remote + "/b"));
    assert(!state.requests.some(url => url.startsWith(summary)));
    assert.equal(await localApp.locator('.project-activity[data-state="run"]').count(), 1);
    await search.fill("alpha");
    assert.equal(await p.locator(".project:visible").count(), 1);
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
    await tiny(p);
    await toggle(localApp);
    await text(p, "本地甲").waitFor();
    assert.equal(await localApp.locator(".project-host").count(), 0);
    await toggle(alpha);
    await text(p, "远程甲").waitFor();
    await text(p, "仅展示最近的会话。").waitFor();
    assert(!state.requests.some((url) => url.startsWith(remote + "/b/")));
    assert.equal(await alpha.locator(".session-more").count(), 0);
    assert.equal(await search.count(), 1);
    await button(p, "全部 4").waitFor();
    await search.fill("甲");
    await button(p, "运行中 2").click();
    assert.equal(await p.locator(".task-card").count(), 2);
    await text(p, "本地甲").waitFor();
    await text(p, "远程甲").waitFor();
    await search.fill("远程甲");
    await button(p, "运行中 1").waitFor();
    assert.equal(await p.locator(".task-card").count(), 1);
    await search.fill("");
    await button(p, "全部 4").click();
    await toggle(alpha, false);
    assert.equal(await alpha.locator(".task-card").count(), 0);
    await toggle(alpha);
    await text(p, "远程甲").waitFor();
    await alpha.locator(".task-card").click();
    await detail.getByText("仅展示最近的消息。").waitFor();
    assert.equal(await more.count(), 0);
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
    // 旧服务无游标时只显示范围说明。支持游标后按需读取，失败不能清除近期内容。
    await more.waitFor();
    assert.deepEqual(pageRequests, []);
    assert.equal(await text(detail, "仅展示最近的消息。").count(), 0);
    assert.equal(await text(detail, oldB.text).count(), 0);
    await shot("09-readonly-recent");
    mode = "page-error";
    await twice(more);
    const retryPage = detail.getByRole("button", { name: /重试/ });
    await retryPage.waitFor();
    assert.deepEqual(pageRequests, ["b-before"]);
    await text(detail, replyB.text).waitFor();
    mode = "";
    await twice(retryPage);
    await text(detail, oldB.text).waitFor();
    assert.equal(await text(detail, replyB.text).count(), 1);
    assert.deepEqual(pageRequests, ["b-before", "b-before"]);
    mode = "b-refresh";
    await button(detail, "刷新").click();
    await text(detail, "乙的新答复").waitFor();
    assert.equal(await text(detail, oldB.text).count(), 1);
    assert.equal(await text(detail, replyB.text).count(), 1);
    assert.equal(pageRequests.length, 2);
    await shot("10-readonly-history");

    // 让旧页迟于新主机的同 ID 会话返回，即使浏览器未能中止请求也须隔离。
    mode = "hold-page";
    const latePage = p.waitForResponse(r => r.url().endsWith(pageB + "?cursor=b-last"));
    await twice(more);
    await wait(() => !!finishPage);
    assert.deepEqual(pageRequests, ["b-before", "b-before", "b-last"]);
    mode = "";
    await back.click();
    await toggle(alpha);
    await alpha.locator(".task-card").click();
    await detail.getByText(/回答 2/).waitFor();
    finishPage();
    await latePage;
    await p.waitForTimeout(80);
    assert.equal(await detail.getByText(/乙的较早记录|乙的迟到消息|乙的新答复/).count(), 0);
    await detail.getByText(/回答 2/).waitFor();
    await back.click();
    await disconnected.waitFor();
    assert.equal(await offline.count(), 0);
    await button(p, "全部 4").waitFor();
    assert(!state.requests.some((url) => url.includes("/offline")));
    const start = state.requests.length;
    await openArchive(p);
    await p.locator(".archive-summary").waitFor();
    assert.equal(await p.locator(".remote-project:visible,.project-host:visible").count(), 0);
    await p.clock.fastForward(9000);
    assert(!state.requests.slice(start).some((url) => url.startsWith(remote + "/")));

    // 正在读取的旧服务项目不能显示空行，已读完的其他主机可以先展开。
    mode = "hold";
    await go();
    await wait(() => !!resumeList);
    await beta.waitFor();
    assert.equal(await alpha.count(), 0);
    await toggle(beta);
    await text(p, "远程乙").waitFor();
    const lateList = p.waitForResponse((r) => r.url().endsWith(pathA));
    resumeList();
    await lateList;
    await alpha.waitFor();
    assert.equal(await alpha.locator(".task-card").count(), 0);
    await text(p, "远程乙").waitFor();

    mode = "error";
    await go();
    await failure.waitFor();
    await beta.waitFor();
    assert.equal(await alpha.count(), 0);
    assert(!(await p.locator("body").innerText()).includes("private"));
    await toggle(localApp);
    await text(p, "本地甲").waitFor();
    mode = "empty";
    const retried = p.waitForResponse(r => r.url().endsWith(pathA));
    await retry.click();
    await retried;
    await failure.waitFor({ state: "hidden" });
    await button(p, "全部 3").waitFor();
    assert.equal(await alpha.count(), 0);
    directory = [workspaces[0]];
    const noSessions = p.waitForResponse(r => r.url().endsWith(pathA));
    await go();
    await noSessions;
    await button(p, "全部 2").waitFor();
    assert.equal(await p.locator(".remote-project:visible").count(), 0);
    assert.equal(await localRows.count(), 2);
    directory = workspaces;
    mode = "malformed";
    await go();
    await failure.waitFor();
    await retry.waitFor();
    assert.equal(await alpha.count(), 0);
    mode = "";
    directory = [];
    await go();
    await localApp.waitFor();
    assert.equal(await p.locator(".remote-project:visible").count(), 0);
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
    await wait(() => summaries().includes(summary + "gamma"));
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
    assert.equal(await gamma.count(), 0);
    await tiny(p);
    await shot("05-projects");
    await button(p, "等待输入 1").click();
    assert.equal(await p.locator(".project:visible").count(), 1);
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
    await failure.waitFor();
    assert.equal(await alpha.count() + await docs.count(), 0);
    await button(p, "全部 3").waitFor();
    await beta.locator('.project-activity[data-state="wait"]').waitFor();
    mode = "missing";
    await retry.click();
    await toggle(alpha);
    await text(alpha, "汇总甲").waitFor();
    await failure.waitFor();
    assert.equal(await docs.count(), 0);
    await button(p, "全部 4").waitFor();

    // 同一工作区旧批次的结果迟到，不得覆盖手动刷新后的快照。
    mode = "late-summary";
    await button(p, "刷新").click();
    await wait(() => !!resumeSummary);
    mode = "new-summary";
    await button(p, "刷新").click();
    await toggle(alpha);
    await text(alpha, "最新的甲").waitFor();
    const delayed = p.waitForResponse(r => r.url().endsWith(summaryA));
    resumeSummary();
    await delayed;
    await p.waitForTimeout(80);
    await text(alpha, "最新的甲").waitFor();
    assert.equal(await text(p, "过期的甲").count(), 0);
    mode = "wrong-host";
    await p.clock.fastForward(12100);
    await failure.waitFor();
    assert.equal(await alpha.count(), 0);
    await count(beta, /^1[+]$/);
    await openArchive(p);
    await p.locator(".archive-summary").waitFor();
    const archived = summaries().length;
    await p.clock.fastForward(25000);
    assert.equal(summaries().length, archived);
    assert.equal(await p.locator(".remote-project:visible").count(), 0);
    assert(!summaries().some(url => url.includes("archived=true")));

    // 普通桌面项目和额外浏览根的零会话行均隐藏。非空根目录仍可访问。
    mode = "";
    directory = archiveWorkspaces;
    const rootC = project(p, "gamma", "/");
    const emptyAlpha = project(p, "alpha", "/");
    const emptyBeta = project(p, "beta", "/");
    const old = project(p, "legacy");
    const archiveCount = n => p.locator(".archive-summary").filter({ hasText: "归档会话 · " + n + " 条" }).waitFor();
    await go();
    await button(p, "全部 6").waitFor();
    assert.equal(await docs.count(), 0);
    await count(rootC, /^1$/);
    await count(old, /^1$/);
    assert.equal(await emptyAlpha.count() + await emptyBeta.count(), 0);
    assert.equal(await p.locator(".remote-project:visible").count(), 4);
    await toggle(rootC);
    await text(rootC, "根目录会话").waitFor();
    await tiny(p);
    await shot("06-roots");

    // 切回普通列表后，迟到的归档回执不能替换同主机、同工作区、同 ID 的活动记录。
    mode = "hold-archive";
    await openArchive(p);
    await wait(() => !!finishArchive);
    mode = "";
    await leaveArchive(p);
    await button(p, "全部 6").waitFor();
    await toggle(alpha);
    await text(alpha, "活动甲").waitFor();
    const staleArchive = p.waitForResponse(r =>
      r.url().includes(summary) && r.url().endsWith("?archived=true"),
    );
    finishArchive();
    await staleArchive;
    await p.waitForTimeout(80);
    await text(alpha, "活动甲").waitFor();
    assert.equal(await text(p, "远程归档甲").count(), 0);

    const begin = archiveGroups.length;
    await openArchive(p);
    await archiveCount(3);
    await wait(() => archiveGroups.length >= begin + 3);
    assert.deepEqual(archiveGroups.slice(begin).sort(), ["one", "three", "two"]);
    assert.equal(await p.locator(".remote-project:visible").count(), 2);
    assert.equal(await docs.count() + await rootC.count() + await old.count(), 0);
    await count(alpha, /^1$/);
    await count(beta, /^1$/);
    await toggle(localRows);
    await toggle(alpha);
    await toggle(beta);
    await text(localRows, "本地归档").waitFor();
    await text(alpha, "远程归档甲").waitFor();
    await text(beta, "远程归档乙").waitFor();
    assert.equal(await text(p, "活动甲").count(), 0);
    assert.equal(await p.locator(".remote-project .session-more").count(), 0);
    assert.equal(await localRows.locator(".session-more").count(), 1);
    await tiny(p);
    await shot("07-archive");
    await search.fill("alpha");
    await archiveCount(1);
    assert.equal(await p.locator(".project:visible").count(), 1);
    await alpha.waitFor();
    await search.fill("归档乙");
    await archiveCount(1);
    await beta.waitFor();
    assert.equal(await alpha.count(), 0);
    await search.fill("");
    await archiveCount(3);

    // 普通会话可写，归档卡片只读。两台主机和本机归档使用相同线程 ID。
    for (const [row, host, key, answer] of [
      [alpha, "alpha", "app-a", "归档中的甲"],
      [beta, "beta", "app-b", "归档中的乙"],
    ]) {
      await toggle(row);
      await row.locator(".task-card").click();
      await detail.locator(".reply .markdown strong").filter({ hasText: answer }).waitFor();
      await detail.getByText(/只读/).waitFor();
      await detail.locator(".project-host").filter({ hasText: host }).waitFor();
      assert(!new URL(p.url()).hash.includes("codex-task"));
      assert.equal(await detail.locator("textarea,input,.composer,.session-more,#interrupt").count(), 0);
      for (const name of ["恢复", "删除", "永久删除", "更多操作", "接入控制", "重新接入", "退出控制", "发送"])
        assert.equal(await button(p, name).count(), 0);
      const path = remote + "/" + key + "/archive?archived=true";
      const before = state.requests.filter(url => url === path).length;
      assert(before >= 1);
      const cursor = "before-" + key;
      const earlier = "归档旧页 · " + host;
      await more.waitFor();
      assert.equal(pageRequests.filter(c => c === cursor).length, 0);
      assert.equal(await detail.getByText(/归档旧页/).count(), 0);
      await twice(more);
      await text(detail, earlier).waitFor();
      assert.equal(await more.count(), 0);
      assert.equal(await detail.getByText(/归档旧页/).count(), 1);
      assert.equal(await text(detail, "记录归档前的检查结果。").count(), 1);
      assert.equal(pageRequests.filter(c => c === cursor).length, 1);
      await button(detail, "刷新").click();
      await wait(() => state.requests.filter(url => url === path).length === before + 1);
      await detail.locator(".reply .markdown strong").filter({ hasText: answer }).waitFor();
      await text(detail, earlier).waitFor();
      assert.equal(await more.count(), 0);
      assert.equal(pageRequests.filter(c => c === cursor).length, 1);
      await tiny(p);
      if (host === "alpha") await shot("08-archive-detail");
      await back.click();
      await archiveCount(3);
    }
    await leaveArchive(p);
    await button(p, "全部 6").waitFor();
    await toggle(beta);
    await text(beta, "活动乙").waitFor();
    assert.equal(await p.locator(".archive-summary,.remote-detail").count(), 0);
    assert.equal(await text(p, "远程归档乙").count(), 0);
    assert(!state.requests.some(url => url.startsWith(remote) && url.includes("/control")));
    assert.deepEqual(state.writes, []);
    await p.close();
    directory = workspaces;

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
      "项目首屏汇总、状态轮询、范围隔离、失联缺项、迟到响应、旧服务预读、共同筛选、只读与归档按需翻页、去重与迟到隔离、只读 Markdown、零会话隐藏、跨主机归档只读、切换隔离及中英文窄屏通过",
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
    if (directory === archiveWorkspaces) {
      const params = new URL(req.url, "http://localhost").searchParams;
      const archived = params.get("archived") === "true";
      if (!url.startsWith(summary)) {
        assert(archived, "归档历史缺少范围参数");
        const alpha = url === remote + "/app-a/archive";
        assert(alpha || url === remote + "/app-b/archive");
        const nextCursor = alpha ? "before-app-a" : "before-app-b";
        const recent = { id: "request", turnId: "end", role: "user", text: "记录归档前的检查结果。" };
        if (params.has("cursor")) {
          const cursor = params.get("cursor");
          assert.equal(cursor, nextCursor);
          pageRequests.push(cursor);
          return {
            archived: true, hasMore: false, nextCursor: null,
            messages: [
              { id: "reply", turnId: "before", role: "assistant", text: "归档旧页 · " + (alpha ? "alpha" : "beta") },
              recent,
            ],
          };
        }
        return {
          archived: true, hasMore: true, nextCursor,
          messages: [
            recent,
            { id: "reply", turnId: "end", role: "assistant", text: alpha ? "**归档中的甲**，布局检查通过。" : "**归档中的乙**，切换测试通过。" },
          ],
        };
      }
      const workspace = directory.find(w => summary + w.id === url);
      assert(workspace);
      if (archived) {
        assert.equal(workspace.archiveRead, true);
        archiveGroups.push(workspace.hostKey);
      }
      const names = archived
        ? { "app-a": "远程归档甲", "app-b": "远程归档乙" }
        : { "app-a": "活动甲", "app-b": "活动乙", "root-c": "根目录会话", old: "旧主机会话" };
      const projects = directory.filter(w => w.hostKey === workspace.hostKey).map(w => ({
        id: w.id, hasMore: false,
        threads: names[w.id] ? [{ ...thread(names[w.id]), id: "archive", status: "idle" }] : [],
      }));
      if (mode === "hold-archive" && archived && workspace.hostKey === "one") {
        finishArchive = () => res.end(JSON.stringify({ archived, projects }));
        return false;
      }
      return { archived, projects };
    }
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
    if (url === pageB) {
      const cursor = new URL(req.url, "http://localhost").searchParams.get("cursor");
      assert(!req.url.includes("archived"));
      if (cursor === null) return {
        messages: mode === "b-refresh"
          ? [replyB, { id: "new", turnId: "turn", role: "assistant", text: "乙的新答复" }] : [replyB],
        hasMore: true, nextCursor: "b-before",
      };
      pageRequests.push(cursor);
      if (cursor === "b-before") {
        if (mode === "page-error") {
          res.writeHead(503).end("{}");
          return false;
        }
        return { messages: [oldB, replyB], hasMore: true, nextCursor: "b-last" };
      }
      assert.equal(cursor, "b-last");
      assert.equal(mode, "hold-page");
      finishPage = () => res.end(JSON.stringify({
        messages: [{ id: "start", turnId: "older", role: "assistant", text: "乙的迟到消息" }],
        hasMore: false, nextCursor: null,
      }));
      return false;
    }
    assert.fail("不应访问未选择的远程资源");
  },
);
