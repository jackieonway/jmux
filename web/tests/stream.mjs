import { run } from "./server.mjs";
import assert from "node:assert/strict";
const ids = new Set();
let attachment = 0,
  attempts = 0,
  socket,
  posts = 0;
await run(
  async ({ browser, base }) => {
    let initiated = 0;
    const page = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
    });
    page.setDefaultTimeout(6000);
    page.on("request", (r) => {
      if (r.url().endsWith("/messages")) initiated++;
    });
    const emit = (revision, kind = "task.snapshot") =>
      socket.send(
        JSON.stringify({
          kind,
          threadId: "one",
          revision,
          turnId: "x",
          itemId: "b",
          delta: "片段",
        }),
      );
    await page.routeWebSocket("**/ws", (ws) => {
      socket = ws;
      ws.onMessage((raw) => {
        const sub = JSON.parse(raw);
        assert.equal(sub.threadId, "one");
        assert.equal(sub.attachment, "v" + attachment);
        attempts++;
        if (attempts > 1) emit(1);
      });
      ws.send(
        JSON.stringify({
          type: "server_hello",
          protocolVersion: 2,
          bootId: "demo",
        }),
      );
    });
    await page.goto(base + "/#/codex-task/one");
    await page.fill("#msg", "草稿");
    assert(await page.isDisabled("#send"));
    for (let n = 0; !attempts && n < 250; n++) await page.waitForTimeout(15);
    assert.equal(attempts, 1);
    emit(2, "task.message.delta");
    const live = () => page.locator("[data-phase=live]").waitFor();
    await live();
    assert.equal(posts, 0);
    assert.equal(attempts, 2);
    assert(await page.isDisabled("#send"));
    await page.locator("#keep-draft").click();
    await page.getByText(/已核对旧稿，可发送|Draft reviewed. Ready to send./).waitFor();
    assert(await page.isEnabled("#send"));
    emit(3, "task.turn.started");
    await page.locator("[data-phase=lost]").waitFor();
    assert(await page.isDisabled("#send"));
    await live();
    assert.equal(attempts, 3);
    assert(await page.isDisabled("#send"));
    await page.locator("#keep-draft").click();
    await page.locator("#send").dblclick();
    await page.getByText(/已受理/).waitFor();
    assert(
      !/已完成|已停止/.test(await page.locator("small[role=status]").innerText()),
    );
    assert.equal(posts, 1);
    await page.fill("#msg", "未知结果");
    await page.click("#send");
    await page.locator("[role=alert]").waitFor();
    const beforeReconnect = posts;
    assert.equal(initiated, 2);
    assert.equal(ids.size, 2);
    await socket.close();
    await page.locator("[data-phase=lost]").waitFor();
    await live();
    assert(await page.isDisabled("#send"));
    assert.equal(posts, beforeReconnect);
    assert.equal(initiated, 2);
    assert.equal(ids.size, 2);
    assert.equal(await page.inputValue("#msg"), "未知结果");
    await page.locator("#discard-draft").click();
    await page.goto(base + "/#/codex-task/one");
    await live();
    assert(await page.isDisabled("#send"));
    assert.equal(posts, beforeReconnect);
    assert.equal(initiated, 2);
    assert.equal(ids.size, 2);
    console.log(
      "应用发起",
      initiated,
      "网络到达",
      posts,
      "操作标识",
      ids.size,
      "未知后新增",
      posts - beforeReconnect,
    );
    console.log(
      "快照前增量、缺帧重取、旧稿复核、受理非完成、断线及重入不重发通过",
    );
  },
  (path, req, res, state) => {
    if (path === "/api/jmux/capabilities")
      return {
        protocolVersion: 2,
        assetRevision: state.revision,
        bootId: "demo",
        capabilities: { taskWrite: true },
      };
    if (path.endsWith("/one"))
      return {
        id: "one",
        revision: 1,
        attachment: "v" + ++attachment,
        status: "completed",
        activeTurnId: null,
        lastStoredTurnId: "first",
        messages: [],
        actions: ["send"],
        prompts: [],
      };
    if (path.endsWith("/release")) return {};
    if (path.endsWith("/messages")) {
      assert.equal(req.headers["x-jmux-assets"], state.revision);
      assert.equal(req.headers["x-jmux-boot"], "demo");
      assert.equal(req.headers["x-jmux-protocol"], "2");
      posts++;
      // 浏览器可能透明重发复用连接上未返回响应头的请求。既核对操作标识，也核对未知后网络计数不再增长。
      let body = "";
      req.on("data", (chunk) => (body += chunk));
      req.on("end", () => {
        const parsed = JSON.parse(body);
        assert(parsed.operationId);
        ids.add(parsed.operationId);
        if (posts === 1) res.writeHead(204).end();
        else req.socket.destroy();
      });
      return false;
    }
  },
);
