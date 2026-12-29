import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run } from "./server.mjs";

const cwd = "D:\\工作区 甲";
const viewToken = "view-must-not-be-in-url";
const taskPath = "/api/jmux/codex-tasks/one";
const chatPath = "/api/providers/dedicated/chat";
const chat = {
  id: "chat",
  claudeSessionId: "chat",
  provider: "claude",
  title: "测试会话",
  cwd,
};
const docText = [
  "[绝对文档](D:%5C工作区%20甲%5C目录%20甲%5C设计.md:9)",
  "[交互预览](./demo.html)",
  "[本地 PDF](./demo.pdf)",
  "[边界文本](./max.txt)",
  "[超限文本](./over.txt)",
  "[环境文件](./.env)",
  "[环境目录](./.env/item)",
  "[外部盘符](E:/outside.txt)",
  "[上级目录](../outside.txt)",
  "[网络共享](//server/share/file)",
  "[设备路径](%5C%5C%3F%5CD:%5Cfile)",
  "[非法协议](javascript:alert%281%29)",
  "[替换文档](./changed.txt)",
].join("\n\n");
const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aQt0AAAAASUVORK5CYII=",
  "base64",
);
const limit = 5 * 1024 * 1024;
function twoPagePDF() {
  const draw = "0 0 0 rg 15 15 120 80 re f";
  const page = (i) =>
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 150 120] /Resources << >> /Contents " +
    i +
    " 0 R >>";
  const stream =
    "<< /Length " + draw.length + " >>\nstream\n" + draw + "\nendstream";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    page(5),
    page(6),
    stream,
    stream,
  ];
  let data = "%PDF-1.4\n",
    table = "xref\n0 7\n0000000000 65535 f \n";
  for (const [index, object] of objects.entries()) {
    table += String(data.length).padStart(10, "0") + " 00000 n \n";
    data += index + 1 + " 0 obj\n" + object + "\nendobj\n";
  }
  return Buffer.from(
    data +
      table +
      "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n" +
      data.length +
      "\n%%EOF",
  );
}
const requests = [],
  writes = [],
  frames = [],
  outside = [],
  errors = [];
const entries = [
  { name: "目录 甲", kind: "directory" },
  { name: "示例.png", kind: "file" },
];
const results = [
  { name: "同名 文件.txt", kind: "file", path: "目录 甲/同名 文件.txt" },
  { name: "同名 文件.txt", kind: "file", path: "目录 乙\\同名 文件.txt" },
  { name: "同名 文件.txt", kind: "file", path: "E:\\跨根\\同名 文件.txt" },
];
// 同一会话先用旧协议验证原边界，再用新协议浏览不同的授权根。
let withDrives = false;
const deep = "D:\\开发\\工作区 甲";
const sessionCwd = () => withDrives ? deep : cwd;
const fileDrives = ["D:\\", "E:\\", "F:\\", "G:\\"];
const fileRoots = [
  { id: "d", path: "D:\\" },
  { id: "e", path: "E:\\" },
  { id: "f", path: "F:\\部分" },
];
const browsing = new Map([
  [deep, { name: "项目说明.txt", kind: "file" }],
  ["D:\\开发", { name: "工作区 甲", kind: "directory" }],
  ["D:\\", { name: "开发", kind: "directory" }],
  ["E:\\", { name: "设计", kind: "directory" }],
  ["E:\\设计", { name: "原型.txt", kind: "file" }],
  ["F:\\部分", { name: "规范.txt", kind: "file" }],
]);
function driveResponse(url, body, res) {
  const file = body.path || body.directory;
  const preview = body.kind === "file";
  const codex = url.startsWith(taskPath + "/");
  assert.equal(url, codex ? taskPath + (preview ? "/file" : "/files") : chatPath + "/files");
  if (file === deep) assert(body.browseRootId == null);
  else {
    const root = fileRoots.find(r => r.id === body.browseRootId);
    assert(root && (file === root.path || file.startsWith(root.path.replace(/\\$/, "") + "\\")));
  }
  if (preview) {
    assert.equal(file, "E:\\设计\\原型.txt");
    res.end(JSON.stringify({ content: "跨盘预览 · 移动端布局检查" }));
    return;
  }
  assert(browsing.has(file), "未授权或跳过了上级目录：" + file);
  res.end(JSON.stringify({
    entries: [browsing.get(file)], hasMore: false, fileRoots, fileDrives,
  }));
}
let allowed = true;
const button = (p, name) => p.getByRole("button", { name, exact: true });
const option = (p, name) => p.getByRole("option", { name, exact: true });
const text = (p, name) => p.getByText(name, { exact: true });
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
      hasTouch: true,
    });
    p.setDefaultTimeout(5500);
    p.on("pageerror", (e) => errors.push(e.name));
    p.on("console", (m) => {
      if (m.text().includes(viewToken)) errors.push("视图凭据进入控制台");
    });
    await p.route("https://blocked.invalid/**", (r) => {
      outside.push("网络请求");
      return r.abort();
    });
    await p.routeWebSocket("**/ws", (ws) => {
      ws.onMessage(() =>
        ws.send(
          JSON.stringify({
            kind: "task.snapshot",
            threadId: "one",
            revision: 1,
          }),
        ),
      );
      ws.send(
        JSON.stringify({
          type: "server_hello",
          protocolVersion: 2,
          bootId: "mock",
        }),
      );
    });
    await p.routeWebSocket("**/shell", (ws) =>
      ws.onMessage((raw) => {
        const f = JSON.parse(raw);
        frames.push(f);
        if (f.type === "init") {
          ws.send(JSON.stringify({ type: "ready", sessionId: "chat" }));
          ws.send(Buffer.from("\x1b[2J\x1b[23;1H❯  \r\n? for shortcuts"));
        }
      }),
    );
    const go = async (path) =>
      p.goto(base + "/?case=" + requests.length + "#/" + path);
    const choose = async (field, which) => {
      const old = await field.inputValue();
      await field.press("End");
      await p.keyboard.insertText("@同名 文件");
      const name = "目录 " + which + "/同名 文件.txt";
      await option(p, name).waitFor();
      assert.equal(await p.locator(".suggestions [role=option]").count(), 2);
      await option(p, name).click();
      assert.equal(await field.inputValue(), old + "@同名 文件.txt ");
    };
    for (const cli of ["codex", "claude"]) {
      await go("new");
      if (cli === "claude")
        await p.locator(".providers button").first().click();
      await p.getByLabel("名称", { exact: true }).fill("demo");
      const prompt = p.locator(".initial-prompt textarea");
      await button(p, "选择目录").click();
      await button(p, "D:\\").click();
      await button(p, cwd).click();
      await button(p, "使用此目录").click();
      if (cli === "claude") {
        await p.getByLabel("名称", { exact: true }).fill("");
        await button(p, "创建专用会话").click();
        await p.getByText(/会创建空白 Claude 会话/).waitFor();
        await button(p,"确认创建").click();
        await p.getByText(/创建被拒绝/).waitFor();
        assert.equal(writes.at(-1).prompt, "");
        assert.equal(writes.at(-1).cli, "claude");
        for (const prefix of ["$", "/"]) {
          await prompt.fill(prefix + "demo");
          await option(p.locator(".suggestions"), prefix === "$" ? "demo" : "/demo").click();
          assert.equal(await prompt.inputValue(), "/demo ");
        }
      }
      await choose(prompt, "甲");
      assert.equal(
        await p.locator(".reference-tags span").getAttribute("title"),
        cwd + "\\目录 甲\\同名 文件.txt",
      );
      await button(
        p,
        cli === "claude" ? "创建专用会话" : "创建 Codex 任务",
      ).click();
      await button(p, "确认创建").click();
      await p.getByText(/创建被拒绝/).waitFor();
      const post = writes.at(-1);
      assert.equal(post.cli, cli);
      assert.equal(post.prompt, (cli === "claude" ? "/demo " : "") + "@" + cwd + "\\目录 甲\\同名 文件.txt ");
      assert.equal(post.rootId, "root");
      assert.equal(post.directoryId, "directory");
      assert(
        requests.some(
          (r) => r.url === "/api/providers/initial/files" && r.body.cli === cli,
        ),
      );
    }
    for (const cli of ["codex", "claude"]) {
      const codex = cli === "codex";
      await go(codex ? "codex-task/one" : "dedicated/chat");
      if (codex) await p.locator("[data-phase=live]").waitFor();
      else await text(p, "已同步 · 文本").waitFor();
      if (codex) {
        await button(p, "编辑").click();
        const editor = p.locator(".goal-editor textarea");
        await choose(editor, "乙");
        await button(p, "保存目标").click();
        await editor.waitFor({ state: "hidden" });
        assert.equal(writes.at(-1).objective, "阅读 @" + cwd + "\\目录 乙\\同名 文件.txt ");
        assert.equal(writes.at(-1).attachment, viewToken);
      }
      const field = codex
        ? p.locator("#msg")
        : p.getByLabel("消息", { exact: true });
      const dialog = p.getByRole("dialog", { name: "文档预览" });
      const close = () => button(dialog, "关闭").click();
      for (const bad of [
        "环境目录",
        "外部盘符",
        "上级目录",
        "网络共享",
        "设备路径",
        "非法协议",
      ])
        assert.equal(await button(p, bad).count(), 0);
      await button(p, "环境文件").click();
      await text(dialog, "已验证的相对路径").waitFor();
      assert.equal(requests.at(-1).body.path, cwd + "\\.env");
      await close();
      await button(p, "绝对文档").click();
      await button(dialog, "下级链接").click();
      await text(dialog, "已验证的相对路径").waitFor();
      assert.equal(requests.at(-1).body.path, cwd + "\\目录 甲\\相邻.txt");
      await close();
      await button(p, "替换文档").click();
      await dialog.getByText(/无法打开文档/).waitFor();
      await close();
      await button(p, "边界文本").click();
      await dialog.locator("pre").waitFor();
      assert.equal(
        await dialog.locator("pre").evaluate((el) => el.textContent.length),
        limit,
      );
      await close();
      await button(p, "超限文本").click();
      await dialog.getByText(/5 MiB/).waitFor();
      assert.equal(await dialog.getByText(/下载/).count(), 0);
      await close();
      await button(p, "交互预览").click();
      const iframe = dialog.frameLocator("iframe");
      await iframe.getByText("切换").click();
      await iframe.getByText("已切换").waitFor();
      await iframe.getByText("外联").click();
      await p.waitForTimeout(120);
      assert.deepEqual(outside, []);
      await close();
      await button(p, "本地 PDF").click();
      for (const i of [1, 2]) {
        if (i > 1) await button(dialog, "下一页").click();
        await dialog
          .locator('canvas[data-rendered="' + i + '"]')
          .waitFor({ timeout: 13000 });
      }
      await close();
      await button(p, "放大图片").waitFor();
      await text(p, "图片不可用").waitFor();
      await button(p, "放大图片").click();
      const zoom = p.getByRole("dialog", { name: "图片预览" });
      await button(zoom, "放大").click();
      await text(zoom, "150%").waitFor();
      assert.equal(await zoom.locator("[download]").count(), 0);
      await button(zoom, "关闭").click();
      await button(p, "文件").click();
      await button(p, "目录 甲/").waitFor();
      assert(await button(p, "↑ " + cwd).isDisabled());
      assert.equal(await p.getByRole("heading", { name: "选择盘符" }).count(), 0);
      assert.equal(await p.getByText(/下载/).count(), 0);
      await button(p, "示例.png").click();
      await p.locator(".file-preview .image-preview").waitFor();
      assert.equal(await p.getByText(/下载/).count(), 0);
      await button(p, "返回目录").click();
      await button(p, "目录 甲/").click();
      await button(p, "↑ " + cwd + "\\目录 甲").waitFor();
      await button(p, "插入当前文件夹").click();
      assert.equal(await field.inputValue(), "@目录 甲 ");
      const old = await field.inputValue();
      await field.fill(old + "@目录 甲\\同名 文件");
      await option(p, "目录 甲/同名 文件.txt").waitFor();
      const query = requests.at(-1).body;
      assert.equal(query.path || query.directory, cwd + "\\目录 甲");
      await field.fill(old);
      await choose(field, "甲");
      await choose(field, "乙");
      assert.equal(await p.locator(".reference-tags span").count(), 3);
      const expected =
        "@" +
        cwd +
        "\\目录 甲 @" +
        cwd +
        "\\目录 甲\\同名 文件.txt @" +
        cwd +
        "\\目录 乙\\同名 文件.txt";
      const before = requests.length;
      await field.press("End");
      await field.pressSequentially("more");
      await p.waitForTimeout(250);
      assert.equal(requests.length, before, "已经选择的短名不重新触发路径搜索");
      await field.fill((await field.inputValue()).slice(0, -4));
      await button(p, "发送").click();
      if (codex) {
        await p.getByText(/未发送/).waitFor();
        assert.equal(writes.at(-1).text.trim(), expected);
        assert.equal(writes.at(-1).attachment, viewToken);
      } else {
        await p.waitForTimeout(300);
        assert.deepEqual(
          frames.filter((f) => f.type === "input").map((f) => f.data),
          ["\x1b[200~" + expected + "\x1b[201~", "\r"],
        );
      }
      console.log(cli, "引用和预览通过");
    }
    withDrives = true;
    for (const cli of ["codex", "claude"]) {
      const codex = cli === "codex";
      const start = requests.length;
      await go(codex ? "codex-task/one" : "dedicated/chat");
      if (codex) await p.locator("[data-phase=live]").waitFor();
      else await text(p, "已同步 · 文本").waitFor();
      const panel = p.getByRole("dialog", { name: "工作区" });
      const field = codex ? p.locator("#msg") : p.getByLabel("消息", { exact: true });
      const capture = async name => {
        assert(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
        if (!process.env.JMUX_PREVIEW_DIR) return;
        await mkdir(process.env.JMUX_PREVIEW_DIR, { recursive: true });
        await p.evaluate(async () => { await document.fonts.ready; document.activeElement?.blur(); });
        await p.screenshot({
          path: join(process.env.JMUX_PREVIEW_DIR, "files-" + cli + "-" + name + ".png"),
          animations: "disabled",
        });
      };
      const up = path => button(panel, "↑ " + path);
      const drives = async () => {
        await button(p, "文件").click();
        await button(panel, "项目说明.txt").waitFor();
        await up(deep).click();
        await button(panel, "工作区 甲/").waitFor();
        await up("D:\\开发").click();
        await button(panel, "开发/").waitFor();
        await up("D:\\").click();
        await panel.getByRole("heading", { name: "选择盘符", level: 3 }).waitFor();
        for (const drive of fileDrives)
          assert.equal(await button(panel, drive).isDisabled(), drive === "G:\\");
      };

      await drives();
      await capture("01-drives");
      await button(panel, "E:\\").click();
      await up("E:\\").waitFor();
      await button(panel, "设计/").click();
      await up("E:\\设计").waitFor();
      await button(panel, "原型.txt").click();
      await text(panel, "跨盘预览 · 移动端布局检查").waitFor();
      await capture("02-preview");
      await button(panel, "插入引用").click();
      await panel.waitFor({ state: "hidden" });
      assert.equal(await field.inputValue(), "@原型.txt ");
      assert.equal(await p.locator(".reference-tags span").getAttribute("title"), "E:\\设计\\原型.txt");

      // 再次打开仍定位原会话目录。部分盘只允许选择已授权的子目录。
      await drives();
      const beforePartial = requests.length;
      await button(panel, "F:\\").click();
      const partial = panel.getByRole("button", { name: /部分/ });
      await partial.waitFor();
      assert.equal(requests.length, beforePartial);
      await capture("03-partial");
      await partial.click();
      await button(panel, "规范.txt").waitFor();
      await up("F:\\部分").waitFor();
      await button(panel, "插入当前文件夹").click();
      await panel.waitFor({ state: "hidden" });
      assert.equal(await field.inputValue(), "@原型.txt @部分 ");
      assert.deepEqual(
        await p.locator(".reference-tags span").evaluateAll(spans => spans.map(span => span.title)),
        ["E:\\设计\\原型.txt", "F:\\部分"],
      );
      const visits = requests.slice(start);
      assert(visits.every(({ body }) => body.expectedRoot === deep));
      assert(visits.every(({ url }) => url.startsWith((codex ? taskPath : chatPath) + "/")));
      assert.deepEqual(visits.map(({ body }) => body.path || body.directory), [
        deep, "D:\\开发", "D:\\", "E:\\", "E:\\设计", "E:\\设计\\原型.txt",
        deep, "D:\\开发", "D:\\", "F:\\部分",
      ]);
      console.log(cli, "原会话逐级返回、切盘、部分授权、跨盘预览与引用通过");
    }
    withDrives = false;
    assert.deepEqual(errors, []);
    assert.deepEqual(outside, []);
    assert(!state.requests.some((u) => u.includes(viewToken)));
    assert(!requests.some((r) => r.body.download || r.body.ticket));
    allowed = false;
    const len = requests.length;
    await go("codex-task/one");
    await p.locator("[data-phase=live]").waitFor();
    await p.fill("#msg", "@同名 文件");
    await p.waitForTimeout(300);
    assert.equal(await button(p, "文件").count(), 0);
    assert.equal(await button(p, "绝对文档").count(), 0);
    assert.equal(requests.length, len);
    console.log("关闭文件能力不查询，视图凭据未进入 URL 和控制台");
  },
  (url, req, res, state) => {
    if (url.endsWith("/capabilities"))
      return {
        assetRevision: state.revision,
        platform: "windows",
        bootId: "mock",
        protocolVersion: 2,
        capabilities: {
          contractVersion: 1,
          terminalWrite: true,
          claudeChat: true,
          claudeHistory: true,
          taskRead: true,
          taskWrite: true,
          taskGoal: true,
          codexControl: true,
          fileRead: allowed,
        },
        providers: {
          claude: { available: true, kinds: ["terminal"] },
          codex: { available: true, kinds: ["terminal", "codex"] },
        },
      };
    if (url.endsWith("/dir-suggestions"))
      return {
        data: {
          home: cwd,
          current: cwd,
          rootId: "root",
          directoryId: "directory",
          roots: [{ id: "root", path: cwd }],
          entries: [],
          suggestions: [],
          exact: true,
        },
      };
    if (url.endsWith("/models"))
      return { models: [{ model: "demo", default: true, efforts: ["low"] }] };
    if (url === taskPath + "/goal")
      return { goal: { objective: "阅读 ", status: "active" } };
    if (url === taskPath)
      return {
        id: "one",
        revision: 1,
        attachment: viewToken,
        status: "idle",
        activeTurnId: null,
        lastStoredTurnId: "turn",
        cwd: sessionCwd(),
        actions: ["send"],
        prompts: [],
        messages: [
          {
            id: "m",
            turnId: "turn",
            type: "agentMessage",
            text: docText,
            images: [
              { kind: "recorded", index: 0 },
              { kind: "recorded", index: 1 },
            ],
          },
        ],
      };
    if (url === "/api/providers/dedicated" && req.method === "GET")
      return { sessions: [{ ...chat, cwd: sessionCwd() }] };
    if (url === chatPath + "/history")
      return {
        session: { ...chat, cwd: sessionCwd() },
        messages: [
          { id: "body", role: "assistant", kind: "text", content: docText },
          {
            id: "photo",
            role: "user",
            kind: "text",
            content: "示例",
            userImages: [{ index: 0 }, { index: 1 }],
          },
        ],
      };
    if (
      url === taskPath + "/item-image" ||
      url.startsWith(chatPath + "/message-images/")
    ) {
      const task = url === taskPath + "/item-image";
      if (task) assert.equal(req.headers["x-jmux-view"], viewToken);
      const fail = task ? req.url.includes("index=1") : url.endsWith("/1");
      if (fail) res.writeHead(403).end();
      else res.writeHead(200, { "content-type": "image/png" }).end(png);
      return false;
    }
    if (url.endsWith("/release")) return {};
    if (req.method === "POST") {
      let raw = "";
      req.on("data", (b) => (raw += b));
      req.on("end", () => {
        const body = JSON.parse(raw);
        if (url === taskPath + "/commands") {
          writes.push(body);
          res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({
            result: { goal: { threadId: "one", objective: body.objective.trim(), status: "active" } },
          }));
          return;
        }
        if (
          url === "/api/providers/dedicated" ||
          url === taskPath + "/messages"
        ) {
          writes.push(body);
          res.writeHead(400, { "content-type": "application/json" }).end("{}");
          return;
        }
        requests.push({ url, body });
        assert.equal(body.expectedRoot, sessionCwd());
        if (url.endsWith("/initial/skills")) {
          assert.equal(body.cli,"claude");
          assert.equal(body.rootId,"root");
          assert.equal(body.directoryId,"directory");
          res.end(JSON.stringify({skills:[{id:"project:demo",name:"demo"}]}));
          return;
        }
        if (url.endsWith("/initial/files")) {
          assert.equal(body.rootId, "root");
          assert.equal(body.directoryId, "directory");
          assert.equal(req.headers["x-jmux-assets"], state.revision);
        } else if (url.startsWith(taskPath + "/")) {
          assert.equal(body.attachment, viewToken);
          assert.equal(req.headers["x-jmux-view"], viewToken);
        } else assert.equal(url, chatPath + "/files");
        if (withDrives) return driveResponse(url, body, res);
        const file = body.path || body.directory;
        assert(file === cwd || file.startsWith(cwd + "\\"));
        if (body.kind !== "file") {
          const list = body.query ? results : file === cwd ? entries : [];
          res.end(JSON.stringify({ entries: list, hasMore: false }));
          return;
        }
        if (file.endsWith("changed.txt")) {
          res.writeHead(403).end();
          return;
        }
        if (file.endsWith(".png")) {
          res.writeHead(200, { "content-type": "image/png" }).end(png);
          return;
        }
        if (file.endsWith(".pdf")) {
          res
            .writeHead(200, { "content-type": "application/pdf" })
            .end(twoPagePDF());
          return;
        }
        if (file.endsWith("over.txt")) {
          res.end(JSON.stringify({ previewUnavailable: true }));
          return;
        }
        const content = file.endsWith("max.txt")
          ? "x".repeat(limit)
          : file.endsWith(".md")
            ? "[下级链接](相邻.txt)"
            : file.endsWith(".html")
              ? '<img src="https://blocked.invalid/f"><button onclick="this.textContent=\'已切换\';fetch(\'https://blocked.invalid/api\').catch(()=>{})">切换</button><a href="https://blocked.invalid/nav">外联</a>'
              : "已验证的相对路径";
        res.end(JSON.stringify({ content }));
      });
      return false;
    }
  },
);
