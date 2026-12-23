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
      const text = "fixture-reply-" + n;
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
  const cli = start("codex", [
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
  ]);
  cli.stdout.resume();
  cli.stderr.resume();
  await until(() => fs.existsSync(control));
  const bridge = await listen(
    net.createServer((socket) => {
      const unix = track(net.connect(control));
      socket.pipe(unix).pipe(socket);
      socket.on("close", () => unix.destroy());
    }),
  );
  ws = new WebSocket("ws://127.0.0.1:" + bridge);
  await once(ws, "open");
  const events = [],
    pending = new Map();
  let seq = 0;
  ws.onmessage = (e) => {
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
  await call("initialize", {
    clientInfo: { name: "probe", version: "1.0" },
    capabilities: { experimentalApi: true },
  });
  ws.send(JSON.stringify({ method: "initialized" }));
  const { thread } = await call("thread/start", {
    cwd: home,
    approvalPolicy: "untrusted",
    sandbox: "read-only",
    ephemeral: false,
  });
  const threadId = thread.id;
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
    await card.waitFor();
    const query = page.locator(".codex input");
    await query.fill(threadId.slice(0, 6));
    await card.click();
    const live = () => page.locator("[data-phase=live]").waitFor();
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
