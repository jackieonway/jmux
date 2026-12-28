import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import { run } from "./server.mjs";

const codex = { id:"solo", provider:"codex", title:"独立控制台", cwd:"/demo" };
const task = { ...codex, id:"bound", title:"绑定终端", codexThreadId:"thread" };
const claude = { id:"chat", provider:"claude", title:"已绑定聊天", claudeSessionId:"chat" };
const mirror = { id:"pane", title:"共享窗格", provider:"codex", tmux:{paneId:"%3"},
  generation:{pid:72, startedAtMs:10}, transcript:"unavailable" };

const btn = (p, name) => p.getByRole("button", {name, exact:true});
const card = (p, title) => p.locator(".terminal-session").filter({hasText:title});
const enter = (p, title) => card(p,title).locator(".enter").click();
const connected = p => p.locator(".terminal-pane").getByText(/已连接/).waitFor();
async function until(predicate) {
  for (let i=0; i<100; i++) {
    if (predicate()) return;
    await delay(30);
  }
  assert.fail("连接状态未按预期变化");
}

for (const platform of ["windows","linux","wsl"]) {
  let revoked = false, allowed = true;
  const windows = platform === "windows";
  const cwd = windows ? "D:\\工作区" : platform === "wsl" ? "/mnt/d/工作区" : "/home/demo/工作区";
  await run(async ({browser,base,state}) => {
    const frames = [];
    let owner, reject;
    async function checkStatus(page, label) {
      const bar = page.locator(".terminal-pane [role=status]");
      const width = page.viewportSize().width;
      assert(await bar.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
      if (windows && process.env.JMUX_TERMINAL_CAPTURES)
        await bar.screenshot({path:process.env.JMUX_TERMINAL_CAPTURES + "/" + label + "-" + width + ".png"});
    }
    const inits = who => frames.filter(f => f.who === who && f.type === "init");
    async function viewer(who) {
      const page = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
      page.setDefaultTimeout(5000);
      // 模拟 HTTPS 上下文，让撤销走正常的重新配对提示。请求只转给隔离测试服务。
      await page.route("https://jmux.test/**", async route => {
        const url = new URL(route.request().url());
        const response = await route.fetch({url:base + url.pathname + url.search});
        await route.fulfill({response});
      });
      await page.routeWebSocket("**/ws", () => {});
      await page.routeWebSocket("**/shell", ws => {
        ws.onClose(() => { if (owner === ws) owner = undefined; });
        ws.onMessage(raw => {
          const frame = JSON.parse(raw);
          frames.push({...frame,who});
          if (frame.type !== "init") return;
          if (frame.mode === "typed-attach") {
            ws.send(JSON.stringify({type:"ready",shellProtocolVersion:1}));
            return;
          }
          assert.equal(frame.mode,"dedicated");
          assert.equal(frame.bootId,"demo");
          assert.equal(frame.assetRevision,state.revision);
          assert.equal(frame.shellProtocolVersion,2);
          if (owner || reject) {
            ws.send(JSON.stringify({type:"error",code:reject || "SESSION_BUSY"}));
            return;
          }
          owner = ws;
          ws.send(JSON.stringify({type:"ready",sessionId:frame.sessionId}));
          if (frame.sessionId === codex.id) ws.send(Buffer.from("private fixture"));
        });
      });
      await page.goto("https://jmux.test/#/list");
      await page.evaluate(() => {
        window.received = 0;
        window.WebSocket = class extends WebSocket {
          constructor(...args) {
            super(...args);
            this.addEventListener("message", e => {
              if (e.data instanceof ArrayBuffer) window.received += e.data.byteLength;
            });
          }
        };
      });

      return page;
    }
    const a = await viewer("a");
    await card(a,codex.title).waitFor();
    assert.equal((await card(a,codex.title).locator("code").innerText()).trim(),cwd);
    assert.equal(await card(a,task.title).count(),0);
    await enter(a,codex.title);
    await connected(a);
    assert(a.url().endsWith("#/dedicated/solo/terminal"));
    assert.deepEqual(inits("a").map(f=>f.sessionId),["solo"]);
    await a.waitForFunction(() => window.received > 0);
    const first = owner;
    const b = await viewer("b");
    await enter(b,codex.title);
    await b.getByText(/终端正被其他页面占用/).waitFor();
    assert.equal(await b.locator(".keys,.xterm").count(),0);
    for (const width of [320,393,390]) {
      await b.setViewportSize({width,height:844});
      await checkStatus(b,"busy");
    }
    assert.equal(await b.evaluate(() => window.received),0);
    assert.equal(owner,first);
    assert.deepEqual(frames.filter(f=>f.who==="b").map(f=>f.type),["init"]);
    await btn(a,"Tab").click();
    await until(() => frames.some(f=>f.who==="a" && f.type==="input" && f.data==="\t"));
    await btn(a,"断开").click();
    await until(() => !owner);
    await btn(a,"连接").waitFor();
    await a.evaluate(() => window.dispatchEvent(new Event("online")));
    await delay(1200);
    assert.equal(inits("a").length,1);
    await btn(b,"连接").click();
    await connected(b);
    await btn(b,"返回").click();
    await card(b,codex.title).waitFor();
    await until(() => !owner);
    for (const [code, label, retry] of [
      ["SESSION_BUSY_OR_GONE", /连接失败/, 1],
      ["SESSION_UNAVAILABLE", /连接失败/, 1],
      ["SESSION_GONE", /终端已结束或不存在/, 0],
    ]) {
      reject = code;
      await enter(b,codex.title);
      await b.getByText(label).waitFor();
      await checkStatus(b,code);
      assert.equal(await btn(b,"连接").count(), retry);
      assert.equal(await b.locator(".keys,.xterm").count(),0);
      await btn(b,"返回").click();
      await card(b,codex.title).waitFor();
    }
    reject = undefined;
    await enter(b,codex.title);
    await connected(b);
    owner.send(JSON.stringify({type:"error",code:"SESSION_EXITED"}));
    await b.getByText(/终端进程已退出/).waitFor();
    await checkStatus(b,"exited");
    assert.equal(await btn(b,"连接").count(),0);
    assert.equal(await b.locator(".keys,.xterm").count(),0);
    await until(() => !owner);
    await b.close();
    await a.reload();
    await connected(a);
    assert.equal(inits("a").length,2);
    const back = async () => {
      await btn(a,"返回").click();
      await card(a,codex.title).waitFor();
      await until(() => !owner);
    };
    await back();
    await a.getByRole("searchbox").fill("独立");
    assert.equal(await a.locator(".terminal-session").count(),1);
    await enter(a,codex.title);
    await connected(a);
    assert.equal(inits("a").length,3);
    await back();
    await a.getByRole("searchbox").fill("");
    await card(a,codex.title).getByRole("button",{name:"更多操作"}).click();
    await btn(a,"打开终端").click();
    await connected(a);
    assert(a.url().endsWith("#/dedicated/solo/terminal"));
    assert.equal(inits("a").length,4);
    const ended = owner;
    owner = undefined;
    await ended.close();
    await a.getByText(/已断开，请在列表检查/).waitFor();
    assert.equal(await a.locator(".keys").count(),0);
    await back();
    if (!windows) {
      await enter(a,mirror.title);
      await connected(a);
      assert.equal(inits("a").at(-1).mode,"typed-attach");
      assert.equal(await a.locator(".keys").count(),0);
      await back();
      await enter(a,claude.title);
      await a.locator(".dedicated-chat").waitFor();
      assert(a.url().endsWith("#/dedicated/chat"));
      await a.getByText("已连接 Claude").waitFor();
      await back();
    }
    const before = inits("a").length;
    allowed = false;
    await a.goto("about:blank");
    await a.goto("https://jmux.test/#/dedicated/solo/terminal");
    await a.getByText("未启用终端控制").waitFor();
    assert.equal(await a.locator(".keys,.xterm").count(),0);
    assert.equal(inits("a").length,before);
    allowed = true;
    await a.reload();
    await connected(a);
    revoked = true;
    await a.evaluate(() => window.dispatchEvent(new Event("jmux:revoked")));
    await a.getByText(/设备授权已失效/).waitFor();
    await until(() => !owner);
    assert.deepEqual(state.writes,[]);
    assert.equal(frames.filter(f=>f.type==="input").length,1);
    console.log(platform,"单次连接、冲突隔离、手动断开、刷新、搜索、菜单、返回、退出、只读和撤销通过");
  },(path,req,res,state)=>{
    if (path === "/api/auth/status") return {isAuthenticated:!revoked,user:{id:1}};
    if (path === "/api/jmux/capabilities") return {
      protocolVersion:2,bootId:"demo",assetRevision:state.revision,platform:windows?"windows":"linux",
      capabilities:{contractVersion:1,terminalWrite:allowed,mirrorRead:!windows,claudeChat:!windows},
    };
    if (path === "/api/providers/dedicated") return {sessions:[{...codex,cwd},task,claude]};
    if (path === "/api/jmux/sessions") return {sessions:[mirror]};
    if (path.endsWith("/pane/detail")) return {session:mirror,messages:[]};
    if (path.endsWith("/chat/history")) return {session:claude,messages:[],hasMore:false};
  });
}
