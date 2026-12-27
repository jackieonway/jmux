import assert from "node:assert/strict";
import { run } from "./server.mjs";

const remote = "/api/jmux/codex-remote",
  local = "/api/jmux/codex-tasks";
const a = "甲 区",
  pathA = remote + "/" + encodeURIComponent(a);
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
const heading = (p) => p.locator(".remote-project h2");
const cards = (p) => p.locator(".remote-project .task-card");
const tiny = async (p) => {
  assert(
    await p
      .locator(".screen.codex")
      .evaluate((el) => el.scrollWidth <= el.clientWidth),
  );
  assert(
    await p
      .locator(".project-source, .remote-project")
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
      (url) => {
        const fetch = window.fetch;
        // 即使底层请求未能及时中止，切换后的页面也不能出现旧工作区的消息。
        window.fetch = (path, init) =>
          fetch(path, path === url ? { ...init, signal: undefined } : init);
      },
      pathA + "/" + id,
    );
    const localSelect = p.getByLabel("本地工作区");
    const remoteSelect = p.getByLabel("远程工作区");
    for (enabled of [undefined, false, "true"]) {
      await p.goto(base + "/?case=" + String(enabled) + "#/codex");
      await text(p, "本地甲").waitFor();
      assert.equal(await button(p, "远程").count(), 0);
      assert.equal(await localSelect.count(), 0);
    }
    enabled = true;
    await p.goto(base + "/?case=on#/codex");
    await text(p, "按项目 · 未归档").waitFor();
    assert.equal(await button(p, "本地").getAttribute("aria-pressed"), "true");
    assert(!state.requests.some((url) => url.startsWith(remote)));
    assert.equal(await localSelect.locator("option").count(), 3);
    await localSelect.selectOption({ label: "D:\\工作 甲" });
    await text(p, "本地甲").waitFor();
    assert.equal(await text(p, "本地乙").count(), 0);
    await button(p, "全部 1").waitFor();
    await localSelect.selectOption("");
    await text(p, "本地乙").waitFor();
    await tiny(p);
    const start = state.requests.length;
    await button(p, "远程").click();
    await text(p, "选择远程工作区以查看会话。").waitFor();
    assert.deepEqual(
      state.requests.slice(start).filter((url) => url.startsWith("/api/")),
      [remote],
    );
    assert.equal(
      await p
        .locator(".session-more,.archive-scope,.task-swipe,.project-toggle")
        .count(),
      0,
    );
    for (const name of ["打开终端", "新建 Codex 任务", "更多操作", "刷新本地"])
      assert.equal(await button(p, name).count(), 0);
    await remoteSelect.selectOption("offline");
    await text(p, "此主机未连接，请在连接恢复后刷新。").waitFor();
    assert(!state.requests.some((url) => url.includes("/offline")));
    assert.deepEqual(
      (await remoteSelect.locator("option").allTextContents()).slice(1, 3),
      ["应用 · alpha", "应用 · beta"],
    );
    await remoteSelect.selectOption(a);
    await text(p, "仅展示最近的会话。").waitFor();
    await text(p, "远程甲").waitFor();
    await tiny(p);
    const search = p.locator(".remote-project input[type=search]");
    await search.fill("乙");
    assert.equal(await cards(p).count(), 0);
    await search.fill("甲");
    await button(p,"运行中 1").click();
    assert.equal(await cards(p).count(), 1);
    await cards(p).click();
    await text(p, "仅展示最近的消息。").waitFor();
    await text(p, "问题").waitFor();
    const answer = p.locator(".remote-project article").last().locator("p");
    assert((await answer.textContent()).startsWith("回答 1\n<img"));
    assert.equal(
      await p
        .locator(
          ".remote-project :is(a,img,script,textarea,input), #send, #msg, #interrupt",
        )
        .count(),
      0,
    );
    assert.equal(new URL(p.url()).hash, "#/codex");
    await tiny(p);
    revision = 2;
    await button(p, "刷新").click();
    await p.getByText(/回答 2/).waitFor();
    await button(p, "返回会话列表").click();
    await text(p, "远程甲").waitFor();
    assert.equal(await p.locator(".remote-project article").count(), 0);
    // 快速切回甲时，必须等待最新列表，不能恢复缓存的同 ID 会话。
    mode = "hold";
    await remoteSelect.selectOption("b");
    await text(p, "正在读取…").waitFor();
    await remoteSelect.selectOption(a);
    for (let i = 0; i < 100 && !resumeList; i++) await p.waitForTimeout(10);
    assert(resumeList);
    assert.equal(await cards(p).count(), 0);
    mode = "";
    resumeList();
    await text(p, "远程甲").waitFor();
    mode = "delay";
    const late = p.waitForResponse((r) => r.url().endsWith(pathA + "/" + id));
    await cards(p).click();
    for (let i = 0; i < 100 && !release; i++) await p.waitForTimeout(10);
    assert(release);
    mode = "";
    await remoteSelect.selectOption("b");
    await text(p, "远程乙").waitFor();
    await cards(p).click();
    await text(p, "乙的回答").waitFor();
    release();
    await late;
    await p.waitForTimeout(80);
    assert.equal(await text(p, "甲的旧消息").count(), 0);
    await text(p, "乙的回答").waitFor();
    await remoteSelect.selectOption("");
    assert.equal(await p.locator(".remote-project article").count(), 0);
    mode = "error";
    await remoteSelect.selectOption(a);
    await button(p, "重试").waitFor();
    assert(!(await p.locator("body").innerText()).includes("private"));
    mode = "empty";
    await button(p, "重试").click();
    await text(p, "暂无会话").waitFor();
    mode = "malformed";
    await button(p, "刷新").click();
    await button(p, "重试").waitFor();
    assert.equal(await cards(p).count(), 0);
    mode = "";
    directory = [];
    await button(p, "刷新").click();
    await text(p, "没有可用的远程工作区。").waitFor();
    assert(await remoteSelect.isDisabled());
    await p.clock.fastForward(18000);
    assert(
      state.requests
        .slice(start)
        .filter((url) => url.startsWith("/api/"))
        .every((url) => url === remote || url.startsWith(remote + "/")),
    );
    assert.deepEqual(state.writes, []);
    await button(p, "本地").click();
    await text(p, "本地甲").waitFor();
    assert.equal(await localSelect.inputValue(), "");
    assert.equal(await heading(p).count(), 0);
    directory = workspaces;
    await button(p, "远程").click();
    await text(p, "选择远程工作区以查看会话。").waitFor();
    assert.equal(await remoteSelect.inputValue(), "");
    await p.close();

    online = false;
    const en = await browser.newPage({
      locale: "en-US",
      viewport: { width: 320, height: 740 },
    });
    en.setDefaultTimeout(5000);
    await en.goto(base + "/#/codex");
    await text(en, "Offline").waitFor();
    await button(en, "Remote").click();
    await en.getByLabel("Remote workspace").selectOption("b");
    await cards(en).click();
    await text(en, "Remote · Read only").waitFor();
    await text(en, "乙的回答").waitFor();
    await tiny(en);
    await button(en, "Back to sessions").click();
    await text(en, "远程乙").waitFor();
    assert.deepEqual(state.writes, []);
    console.log(
      "能力缺省关闭、本地筛选、双主机同名项目、只读详情、延迟返回、刷新、异常及中英文 320 像素检查通过",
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
        tasks: [{ id, title: "本地甲", cwd: "D:\\工作 甲", status: "active" }],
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
    if (mode === "hold" && (url === pathA || url === remote + "/b")) {
      if (url === pathA)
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
              "回答 " + revision + "\n<img src='/private'> " + "x".repeat(1500),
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
