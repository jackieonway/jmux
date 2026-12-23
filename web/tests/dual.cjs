// 仅在新网络命名空间内运行。两个真实 App Server 客户端，模型响应为本地合成 SSE。
const assert = require("node:assert/strict"),
  fs = require("node:fs"),
  http = require("node:http"),
  net = require("node:net");
const { once } = require("node:events"),
  wait = require("node:timers/promises").setTimeout;
module.exports = async ({
  home,
  control,
  opts,
  listen,
  track,
  start,
  until,
}) => {
  assert.deepEqual(Object.keys(require("node:os").networkInterfaces()), ["lo"]);
  console.log(
    require("node:child_process")
      .execFileSync("codex", ["--version"], opts)
      .toString()
      .trim(),
  );
  let count = 0,
    hold = false,
    ws;
  const modelPort = await listen(
    http.createServer(async (req, res) => {
      let raw = "";
      for await (const chunk of req) raw += chunk;
      if (req.method !== "POST" || !req.url.startsWith("/v1/responses")) {
        res.writeHead(404);
        res.end();
        return;
      }
      const n = ++count;
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      const send = (type, data) =>
        res.write(
          `event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`,
        );
      send("response.created", {
        response: { id: "resp_" + n, status: "in_progress", output: [] },
      });
      await wait(250);
      if (process.env.JMUX_APPROVAL_TEST && n === 3) {
        const tools = JSON.parse(raw).tools.map((t) => t.name);
        const name = tools.includes("exec_command")
          ? "exec_command"
          : "shell_command";
        const command = 'sh -c "printf jmux-approval-fixture"';
        const item = {
          type: "function_call",
          id: "fc_fixture",
          call_id: "fixture_approval_call",
          name,
          arguments: JSON.stringify(
            name === "exec_command" ? { cmd: command } : { command },
          ),
        };
        send("response.output_item.added", { output_index: 0, item });
        send("response.output_item.done", { output_index: 0, item });
        send("response.completed", {
          response: { id: "resp_" + n, status: "completed", output: [item] },
        });
        res.end();
        return;
      }
      const text = process.env.JMUX_VISUAL_TEST && n === 1
        ? `扫码配对：\n\n![当前会话图片](${home}/.codex/visualizations/2026/12/23/${threadId}/pair.png)`
        : "fixture-reply-" + n;
      const item = {
        type: "message",
        id: "msg_" + n,
        role: "assistant",
        content: [{ type: "output_text", text }],
      };
      send("response.output_item.added", {
        output_index: 0,
        item: { ...item, content: [] },
      });
      send("response.output_text.delta", {
        output_index: 0,
        content_index: 0,
        item_id: item.id,
        delta: text,
      });
      if (hold) return; // remains in progress until the browser interrupts it
      send("response.output_item.done", { output_index: 0, item });
      send("response.completed", {
        response: { id: "resp_" + n, status: "completed", output: [item] },
      });
      res.end();
    }),
  );
  const skill = home + "/.codex/skills/local-example";
  if (process.env.JMUX_INPUT_TEST) {
    fs.mkdirSync(skill, { recursive: true });
    fs.writeFileSync(
      skill + "/SKILL.md",
      "---\nname: local-example\ndescription: isolated test\n---\nReply briefly.",
    );
    fs.writeFileSync(home + "/input.txt", "demo");
    fs.symlinkSync("/nonexistent", home + "/outside-link");
  }
  const cliArgs = [
    "app-server",
    "--listen",
    "unix://" + control,
    "-c",
    'model_provider="localtest"',
    "-c",
    'model="gpt-5"',
    "-c",
    `model_providers.localtest={name="localtest",base_url="http://127.0.0.1:${modelPort}/v1",wire_api="responses",requires_openai_auth=false}`,
    "-c",
    "analytics.enabled=false",
    "-c",
    "check_for_update_on_startup=false",
  ];
  async function launch() {
    const child = start("codex", cliArgs);
    child.stdout.resume();
    child.stderr.resume();
    await until(() => fs.existsSync(control));
    return child;
  }
  const cli = await launch();
  const bridge = await listen(
    net.createServer((socket) => {
      const unix = track(net.connect(control));
      socket.pipe(unix).pipe(socket);
      socket.on("close", () => unix.destroy());
    }),
  );
  const events = [],
    pending = new Map();
  let seq = 0;
  const receive = (e) => {
    const v = JSON.parse(e.data);
    if (v.method) {
      events.push(v);
      return;
    }
    pending.get(v.id)?.(v);
    pending.delete(v.id);
  };
  const call = (method, params) =>
    new Promise((ok, fail) => {
      const id = ++seq;
      const timer = setTimeout(() => fail(Error(method + " timeout")), 8000);
      pending.set(id, (v) => {
        clearTimeout(timer);
        if (v.error) fail(Error(method + " failed"));
        else ok(v.result);
      });
      ws.send(JSON.stringify({ id, method, params }));
    });
  async function connect() {
    ws = new WebSocket("ws://127.0.0.1:" + bridge);
    await once(ws, "open");
    ws.onmessage = receive;
    await call("initialize", {
      clientInfo: { name: "probe", version: "1.0" },
      capabilities: { experimentalApi: true },
    });
    ws.send(JSON.stringify({ method: "initialized" }));
  }
  await connect();
  const { thread } = await call("thread/start", {
    cwd: home,
    approvalPolicy: "untrusted",
    sandbox: "read-only",
    ephemeral: false,
  });
  const threadId = thread.id;
  if (process.env.JMUX_VISUAL_TEST) {
    const dir=`${home}/.codex/visualizations/2026/12/23/${threadId}`;
    fs.mkdirSync(dir,{recursive:true});
    fs.copyFileSync(require("node:path").join(__dirname,"../public/icon-192.png"),dir+"/pair.png");
  }
  if (process.env.JMUX_TERMINAL_TEST === "1") {
    fs.mkdirSync(home+"/my project/文件目录",{recursive:true});
    fs.writeFileSync(home+"/my project/文件目录/HelloWorld.rs","demo");
    const cli = require("node:child_process").execFileSync("which", ["codex"], opts).toString().trim();
    fs.symlinkSync(cli, home + "/codex");
    fs.symlinkSync(process.execPath, home + "/node");
    fs.symlinkSync("/usr/bin/tmux", home + "/tmux");
    opts.env.JMUX_TMUX_SOCKETS = JSON.stringify([{ path: home + "/test.sock" }]);
  }
  const send = (text) =>
    call("turn/start", { threadId, input: [{ type: "text", text }] });
  const trace = [];
  const begin = performance.now();
  const mark = (actor, action) =>
    trace.push({ ms: Math.round(performance.now() - begin), actor, action });
  await send("fixture-first");
  await until(() => events.some((e) => e.method === "turn/completed"));
  mark("外端", "创建测试线程并完成首轮");
  console.log("外端已创建测试线程并完成首轮");
  const saved = process.env.JMUX_SAVED_TEST === "1";
  if (saved) {
    // 重启隔离的测试进程，保留磁盘历史，不保留内存中的活动线程。
    ws.close();
    cli.kill();
    await once(cli, "exit");
    fs.rmSync(control, { force: true });
    await launch();
    await connect();
  }
  return async function shared(page) {
    const writes = [];
    page.on("request", (r) => {
      if (r.method() === "POST" && /\/(messages|interrupt)$/.test(r.url())) {
        const b = r.postDataJSON();
        writes.push({ turn: b.expectedTurnId, id: b.operationId });
      }
    });
    page.on("response", (r) => {
      if (r.status() >= 400)
        console.log(
          "接口状态",
          r.status(),
          new URL(r.url()).pathname.split("/")[3],
        );
    });
    await page.locator("nav button").nth(1).click();
    const card = page.locator(`[data-id="${threadId}"]`);
    const picture = process.env.JMUX_VISUAL_TEST ? page.waitForResponse(r=>r.url().includes("/item-image?")) : null;
    await card.waitFor();
    if (saved) {
      assert.equal(await card.locator(".badge").getAttribute("data-state"), "ready");
      await card.getByText("已保存").waitFor();
    }
    const query = page.locator(".codex input");
    await query.fill(threadId.slice(0, 6));
    await card.click();
    const live = () => page.locator("[data-phase=live]").waitFor();
    if (picture) {
      const response = await picture;
      assert.equal(response.status(),200);
      assert.equal(response.headers()["content-type"],"image/png");
      assert.match(response.headers()["cache-control"], /\bno-store\b/);
      await page.waitForFunction(()=>document.querySelector('.image-preview img')?.naturalWidth===192);
      await page.getByRole('button',{name:'放大图片'}).click();
      await page.waitForFunction(()=>document.querySelector('.image-viewer img')?.naturalWidth===192);
      assert.equal(await page.getByText('图片不可用').count(),0);
      console.log('真实 App Server 跨工作区会话图片读取、解码及放大通过');
      ws.close(); return;
    }
    if (process.env.JMUX_TERMINAL_TEST === "1") {
      const tmux = (...args) => require("node:child_process").execFileSync(
        "/usr/bin/tmux", ["-S", home + "/test.sock", "-f", "/dev/null", ...args], opts);
      const btn = name => page.getByRole("button", {name, exact: true});
      const open = async () => { await live(); await btn("打开终端").click(); };
      const connected = async () => {
        await page.locator('.terminal-pane [role=status]').filter({hasText: '已连接'}).waitFor();
        await page.waitForFunction(() => /codex|openai/i.test(document.querySelector('.xterm-rows')?.textContent || ''));
      };
      tmux("new-session", "-d", "-s", "isolated", home + "/codex", "--sandbox", "read-only");
      try {
        await live();
        await page.fill('#msg','@hlwrs');
        await page.getByRole('option',{name:/HelloWorld/}).click();
        assert.equal(await page.inputValue('#msg'),`@${home}/my project/文件目录/HelloWorld.rs `);
        await page.fill('#msg','@文目');
        await page.getByRole('option',{name:/文件目录/}).click();
        assert.equal(await page.inputValue('#msg'),`@${home}/my project/文件目录 `);
        await page.fill('#msg','');
        await open();
        await connected();
        const target=page.locator('[data-route=dedicated]');
        const id=await target.getAttribute('data-target');
        const meta=await page.evaluate(async () => (await (await fetch('/api/providers/dedicated')).json()).sessions);
        assert.equal(meta.find(s=>s.id===id)?.codexThreadId,threadId);
        const history = async () => {
          try {await page.waitForFunction(() => document.querySelector('.xterm-rows')?.textContent.includes('fixture-first'),null,{timeout:6000});}
          catch (e) {console.log('隔离终端：',await page.locator('.terminal-pane').innerText());throw e;}
        };
        await history();
        await btn('返回').click();
        await open();
        await connected();
        assert.equal(await target.getAttribute('data-target'),id);
        await history();
        assert.equal(writes.length, 0);
        assert.equal(count, 1);
        await page.goto(new URL('/#/new',page.url()).href);
        await btn('my project/').click();
        await btn('文件目录/').click();
        assert.equal(await page.getByLabel('工作目录').inputValue(),'~/my project/文件目录/');
        await btn('上一级').click();
        await btn('文件目录/').waitFor();
        console.log('目录选择与文件、目录模糊检索通过');
        console.log('真实 Codex 终端直达原线程并复用 PTY，未选中同目录镜像或发送输入');
      } finally { tmux('kill-server'); ws.close(); }
      return;
    }
    const message = (text) =>
      page
        .locator(".conversation main")
        .getByText(text, { exact: true })
        .waitFor();
    await message("fixture-first");
    await live();
    mark("浏览器", "从项目列表进入，匹配首轮历史和订阅快照");
    console.log("列表进入同一线程，历史与订阅一致");
    async function post(button, suffix) {
      const [r] = await Promise.all([
        page.waitForResponse((r) => r.url().endsWith("/" + suffix)),
        page.click(button),
      ]);
      assert.equal(r.status(), 204);
    }
    if (saved) {
      const loaded = async () => (await call("thread/loaded/list", {})).data.includes(threadId);
      assert.equal(await loaded(), false);
      await page.fill("#msg", "fixture-resume");
      assert.equal(await loaded(), false);
      await post("#send", "messages");
      await message("fixture-resume");
      await live();
      assert.equal(await loaded(), true);
      const history = async () => (await call("thread/turns/list", {
        threadId, limit: 3, sortDirection: "desc", itemsView: "notLoaded",
      })).data;
      await until(async () => (await history())[0]?.status === "completed");
      assert.equal((await history()).length, 2);
      assert.equal(writes.length, 1);
      assert.equal(writes[0].turn, null);
      console.log("已保存线程：浏览和起草未唤醒，发送只恢复原线程一次，第二客户端确认两轮历史");
      ws.close();
      return;
    }
    await page.fill("#msg", "fixture-idle");
    await post("#send", "messages");
    mark("浏览器", "空闲发送，收到 204 受理响应");
    await until(
      () => events.filter((e) => e.method === "turn/completed").length >= 2,
    );
    await message("fixture-idle");
    await live();
    const read = () =>
      call("thread/turns/list", {
        threadId,
        limit: 1,
        sortDirection: "desc",
        itemsView: "notLoaded",
      });
    const idle = await read();
    assert.equal(idle.data[0].status, "completed");
    assert.equal(writes[0].turn, null);
    mark("外端", "读取同一线程，确认新轮已完成");
    console.log("浏览器空闲发送，第二客户端确认同线程完成");
    if (process.env.JMUX_APPROVAL_TEST) {
      await page.fill("#msg", "approval-test");
      await post("#send", "messages");
      await page.locator(".pending").click();
      const cancel = page.getByRole("button", { name: "取消请求" });
      await cancel.waitFor();
      const [result] = await Promise.all([
        page.waitForResponse((r) => r.url().includes("/prompts/")),
        cancel.click(),
      ]);
      assert.equal(result.status(), 204);
      await page.locator(".pending").waitFor({ state: "detached" });
      await live();
      await until(async () => (await read()).data[0].status !== "inProgress");
      console.log("App Server 实际请求，按允许项取消、撤卡并回闲通过");
      ws.close();
      return;
    }
    if (process.env.JMUX_INPUT_TEST) {
      await require("./input-real.cjs")({
        page,
        post,
        events,
        live,
        until,
        skill,
        home,
        read,
        writes,
      });
      ws.close();
      return;
    }
    await page.fill("#msg", "fixture-steer");
    hold = true;
    const next = await send("fixture-external");
    mark("外端", "启动新轮，模型桩保持流式输出");
    await message("fixture-reply-3");
    await live();
    await page.locator(".review").waitFor();
    assert(await page.isDisabled("#send"));
    mark("浏览器", "已显示新轮，旧稿禁发；复核后追问");
    await page.locator(".review button").click();
    await post("#send", "messages");
    await live();
    const ongoing = await read();
    assert(
      ongoing.data[0].id === next.turn.id &&
        ongoing.data[0].status === "inProgress",
    );
    assert(writes[1].turn === next.turn.id);
    mark("外端", "核对追问目标与运行中轮次一致");
    console.log("外端换轮、旧稿禁发、明确复核及同轮追问通过");
    page.once("dialog", (dialog) => dialog.accept());
    await post("#interrupt", "interrupt");
    mark("浏览器", "确认目标轮次并请求中断");
    await page.getByText(/已停止/).waitFor();
    assert(writes[2].turn === next.turn.id);
    assert.equal((await read()).data[0].status, "interrupted");
    mark("外端", "读取原线程确认轮次已中断");
    assert.equal(new Set(writes.map((x) => x.id)).size, 3);
    hold = false;
    shared.drop = true;
    const turns = () =>
      events.filter((e) => e.method === "turn/started").length;
    const before = turns();
    await page.fill("#msg", "fixture-uncertain");
    await page.click("#send");
    await page.locator("[role=alert]").waitFor();
    await message("fixture-uncertain");
    await live();
    assert(shared.accepted);
    assert(await page.isDisabled("#send"));
    await page.waitForTimeout(850);
    assert.equal(turns(), before + 1);
    assert.equal(writes.length, 4);
    mark("故障注入", "受理后丢弃响应，浏览器锁定旧稿，外端仅见一个新轮");
    console.log("真实服务受理后丢弃响应，App Server 仅新增一轮，原稿锁定");
    await page.locator(".compact button").first().click();
    await card.waitFor();
    if (saved) {
      assert.equal(await card.locator(".badge").getAttribute("data-state"), "ready");
      await card.getByText("已保存").waitFor();
    }
    assert((await query.inputValue()) === threadId.slice(0, 6));
    console.log("定向中断经第二客户端确认，返回保留查询");
    mark("浏览器", "返回原项目列表，确认搜索条件保留");
    if (process.env.JMUX_REVIEW)
      fs.writeFileSync(
        require("node:path").join(process.env.JMUX_REVIEW, "dual.json"),
        JSON.stringify(trace, null, 2),
        { mode: 0o600 },
      );
    shared.drop = false;
    await page.goto(new URL("/#/new", page.url()).href);
    await page.getByLabel("名称").fill("native_test");
    await page.getByLabel("初始提示").fill("native-start-fixture");
    await page.getByRole("button", {name:"创建专用会话",exact:true}).click();
    await page.getByRole("button", {name:"确认创建",exact:true}).click();
    await page.locator("[data-route=codex-task]").waitFor();
    const createdId = await page.locator("[data-route=codex-task]").getAttribute("data-target");
    assert(createdId && createdId !== threadId);
    await page.getByText("native-start-fixture",{exact:true}).waitFor();
    const created = await call("thread/read", {threadId:createdId});
    assert.equal(created.thread.name, "native_test");
    console.log("真实 App Server：新建 Codex 任务、命名、初始提示及直接打开通过");
    await until(async () => (await call("thread/turns/list", {threadId:createdId, limit:1,sortDirection:"desc",itemsView:"notLoaded"})).data[0]?.status === "completed");
    const imageData = fs.readFileSync(require("node:path").join(__dirname,"../public/icon-192.png")).toString("base64");
    await call("turn/start", {threadId:createdId,input:[{type:"text",text:"external-image-fixture"},{type:"image",url:"data:image/png;base64,"+imageData}]});
    await page.getByText("external-image-fixture",{exact:true}).waitFor();
    await page.locator('img[alt="会话图片"]').last().waitFor();
    console.log("真实 App Server：外端发送的图片在手机页面可预览");
    ws.close();
  };
};
