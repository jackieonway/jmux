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
    const cwd = btn("选择目录");
    await p.getByText("/home/demo",{exact:true}).waitFor();
    assert.equal(await btn("详情").count(), 0);
    await cwd.click();
    const parent = btn("上一级"), pathInput = p.getByLabel("目录路径");
    await btn("project").waitFor();
    await parent.click();
    assert.equal(await pathInput.inputValue(), "/home");
    await parent.click();
    assert.equal(await pathInput.inputValue(), "/");
    assert(await parent.isDisabled());
    await btn("srv").click();
    assert.equal(await pathInput.inputValue(), "/srv");
    await btn("主目录").click();
    assert.equal(await pathInput.inputValue(), "/home/demo");
    await p.getByLabel("搜索子目录").fill("proj");
    await btn("project").waitFor();
    await pathInput.fill("/srv/手动 目录");
    await btn("使用此目录").click();
    await p.getByText("/srv/手动 目录",{exact:true}).waitFor();
    await btn("创建专用会话").click();
    const request = p.waitForRequest(r => r.method() === "POST" && r.url().endsWith("/dedicated"));
    await btn("确认创建").click();
    assert.equal((await request).postDataJSON().cwd, "/srv/手动 目录");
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
    if (path.endsWith("/dir-suggestions")) {
      const prefix = new URL(req.url, "http://localhost").searchParams.get("prefix");
      const suggestions = {
        "~": ["/home/demo/project"],
        "/home/demo": ["/home/demo/project"],
        "~/p": ["/home/demo/project"],
        "/home": ["/home/demo"],
        "/": ["/home", "/srv"],
      }[prefix] ?? [];
      return { data: { home: "/home/demo", suggestions } };
    }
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
