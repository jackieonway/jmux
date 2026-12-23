import assert from "node:assert/strict";
import { run } from "./server.mjs";
let enabled = false,
  posts = 0;
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({ locale: "zh-CN" });
    p.setDefaultTimeout(3500);
    const btn = (name) => p.getByRole("button", { name, exact: true });
    await p.goto(base + "/#/new");
    assert(await btn("创建专用会话").isDisabled());
    await p.goto(base + "/#/dedicated/demo");
    await p.getByText("未启用终端控制").waitFor();
    assert.equal(await btn("连接").count(), 0);
    enabled = true;
    await p.reload();
    let ws;
    const frames = [];
    await p.routeWebSocket("**/shell", (socket) => {
      ws = socket;
      socket.onMessage((raw) => {
        const m = JSON.parse(raw);
        frames.push(m.type);
        if (m.type === "init")
          socket.send(
            JSON.stringify({
              type: "ready",
              sessionId: "demo",
              shellProtocolVersion: 1,
            }),
          );
      });
    });
    await btn("连接").click();
    await btn("结束").click();
    await btn("确认结束").waitFor();
    await ws.close();
    await p.getByText("已失去控制权").waitFor();
    assert.equal(await btn("确认结束").count(), 0);
    await btn("取消").click();
    await p.locator("dialog").waitFor({ state: "hidden" });
    await p.goto(base + "/#/terminal/demo");
    await p.locator(".xterm").waitFor();
    assert.equal((await btn("改名").count()) + (await btn("结束").count()), 0);
    assert(!frames.some((f) => ["rename", "close"].includes(f)));
    await p.goto(base + "/#/new");
    await p.getByLabel("名称").fill("test");
    await p.getByLabel("工作目录").fill("~/p");
    await p
      .locator('datalist option[value="~/project"]')
      .waitFor({ state: "attached" });
    await btn("创建专用会话").click();
    await btn("确认创建").click();
    await btn("查看终端列表").waitFor();
    assert(await btn("创建专用会话").isDisabled());
    await btn("查看终端列表").click();
    await p.locator("[data-route=list]").waitFor();
    await p.waitForTimeout(300);
    assert.equal(posts, 1);
    assert(state.requests.includes("/api/providers/dedicated"));
    assert.equal(state.writes.length, 1);
    console.log("能力关闭、丢失租约、共享禁管理、目录建议和未知结果锁定通过");
  },
  (path, req, res, state) => {
    if (path.endsWith("/capabilities"))
      return {
        bootId: "test",
        assetRevision: state.revision,
        protocolVersion: 2,
        capabilities: { terminalWrite: enabled },
      };
    if (path.endsWith("/dir-suggestions"))
      return { data: { suggestions: ["project"] } };
    if (path.endsWith("/detail"))
      return {
        session: {
          id: "demo",
          tmux: { paneId: "demo" },
          generation: { pid: 1 },
        },
        messages: [],
      };
    if (path.endsWith("/dedicated") && req.method === "POST") {
      posts++;
      res.statusCode = 503;
      res.end("{}");
      return false;
    }
    return undefined;
  },
);
