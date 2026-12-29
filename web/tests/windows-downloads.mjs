import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs/promises";
import { unzipSync } from "fflate";
import { run } from "./server.mjs";

const cwd = "D:\\";
const name = "合成 甲.apk";
const file = "E:\\产物 甲\\" + name;
const view = "mock-private-view";
const task = "/api/jmux/codex-tasks/one";
const chat = "/api/providers/dedicated/chat";
const dedicated = {
  id: "chat",
  claudeSessionId: "chat",
  provider: "claude",
  title: "模拟",
  cwd,
};
const markdown =
  "[产物](E:%5C产物%20甲%5C合成%20甲.apk)\n\n[未授权](E:/outside.apk)\n\n[越界](E:/x/../outside.apk)";
const url =
  "/api/jmux/downloads/12345678-1234-4234-b123-123456789abc/" +
  encodeURIComponent(name);
const content = Buffer.alloc(5 * 1024 * 1024 + 1439);
for (let i = 0; i < content.length; i++) content[i] = (i ^ (i >> 7)) % 251;
const hash = (data) => createHash("sha256").update(data).digest("hex");
const digest = hash(content);
const limit = 64 * 1024 * 1024;
let size = content.length,
  mode = "normal",
  cap = true,
  aborted = 0;
const seen = [];
const btn = (p, name) => p.getByRole("button", { name, exact: true });
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
      isMobile: true,
      hasTouch: true,
      acceptDownloads: true,
    });
    p.setDefaultTimeout(10000);
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.name));
    await p.addInitScript(() => {
      window.shared = [];
      window.support = true;
      navigator.canShare = ({ files }) =>
        window.support &&
        files.length === 1 &&
        files[0].type === "application/zip";
      navigator.share = async ({ files }) => {
        window.shared.push(files[0].name);
        throw new DOMException("", window.failure || "AbortError");
      };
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
        if (JSON.parse(raw).type === "init") {
          ws.send(JSON.stringify({ type: "ready", sessionId: "chat" }));
          ws.send(Buffer.from("\x1b[2J\x1b[23;1H❯  \r\n? for shortcuts"));
        }
      }),
    );
    const saved = async (link, archive = false) => {
      const [d] = await Promise.all([p.waitForEvent("download"), link.click()]);
      assert.equal(d.suggestedFilename(), archive ? "合成 甲.zip" : name);
      const bytes = await fs.readFile(await d.path());
      if (archive) {
        const files = unzipSync(bytes);
        assert.deepEqual(Object.keys(files), [name]);
        assert.equal(hash(files[name]), digest);
      } else assert.equal(hash(bytes), digest);
      await d.delete();
    };
    const dialog = p.getByRole("dialog", { name: "文档预览" });
    const close = () => btn(dialog, "关闭").click();
    const open = async () => {
      await btn(p, "产物").click();
      await dialog.getByText(/Android 安装包/).waitFor();
    };
    for (const cli of ["codex", "claude"]) {
      const codex = cli === "codex";
      await p.goto(
        base +
          "/?" +
          cli +
          "#/" +
          (codex ? "codex-task/one" : "dedicated/chat"),
      );
      if (codex) await p.locator("[data-phase=live]").waitFor();
      else await p.getByText("已同步 · 文本", { exact: true }).waitFor();
      assert.equal(await btn(p, "越界").count(), 0);
      await btn(p, "未授权").click();
      await dialog.getByText(/无法打开文档/).waitFor();
      assert.equal(await dialog.getByText(/下载/).count(), 0);
      await close();
      size = content.length;
      await open();
      await saved(btn(dialog, "下载"));
      await saved(btn(dialog, "校验下载"));
      // 预览后产物变大，必须按新票据重新检查内存上限。
      size = limit + 1;
      const before = state.requests.filter((r) => r === url).length;
      await btn(dialog, "校验下载").click();
      await dialog.getByText("超过 64 MiB，请用普通下载").waitFor();
      assert.equal(state.requests.filter((r) => r === url).length, before);
      size = content.length;
      await close();
      await open();
      mode = "wrong-name";
      await btn(dialog, "校验下载").click();
      await btn(dialog, "重试下载").waitFor();
      mode = "truncated";
      const response = p.waitForResponse((r) => r.url().endsWith(url));
      await btn(dialog, "重试下载").click();
      await response;
      await btn(dialog, "重试下载").waitFor();
      mode = "held";
      const waiting = p.waitForResponse((r) => r.url().endsWith(url));
      await btn(dialog, "重试下载").click();
      await waiting;
      await btn(dialog, "取消下载").click();
      await btn(dialog, "校验下载").waitFor();
      const zip = p.waitForResponse((r) =>
        r.url().endsWith(codex ? task + "/file" : chat + "/files"),
      );
      await btn(dialog, "打包为 ZIP 下载").click();
      await zip;
      await btn(dialog, "取消").click();
      await btn(dialog, "打包为 ZIP 下载").waitFor();
      const closing = p.waitForResponse((r) =>
        r.url().endsWith(codex ? task + "/file" : chat + "/files"),
      );
      await btn(dialog, "打包为 ZIP 下载").click();
      await closing;
      await close();
      await open();
      mode = "truncated";
      await btn(dialog, "打包为 ZIP 下载").click();
      await dialog.getByText(/未收到完整文件/).waitFor();
      mode = "normal";
      await p.evaluate((enable) => (window.support = enable), codex);
      await btn(dialog, "打包为 ZIP 下载").click();
      await saved(dialog.getByRole("link", { name: "保存 ZIP" }), true);
      if (codex) {
        await btn(dialog, "分享 ZIP").click();
        assert.deepEqual(await p.evaluate(() => window.shared), [
          "合成 甲.zip",
        ]);
        assert.equal(await dialog.getByText(/分享失败/).count(), 0);
        await p.evaluate(() => (window.failure = "NotAllowedError"));
        await btn(dialog, "分享 ZIP").click();
        await dialog.getByText(/分享失败/).waitFor();
      } else assert.equal(await btn(dialog, "分享 ZIP").count(), 0);
      await close();
      for (size of [limit, limit + 1, undefined]) {
        await open();
        assert.equal(
          await btn(dialog, "下载").count(),
          Number(size !== undefined),
        );
        assert.equal(
          await btn(dialog, "校验下载").count(),
          Number(size === limit),
        );
        assert.equal(
          await btn(dialog, "打包为 ZIP 下载").count(),
          Number(size === limit),
        );
        await close();
      }
      await btn(p, "文件").click();
      await btn(p, "根目录.txt").waitFor();
      await btn(p.locator(".file-row"), "下载").waitFor();
      console.log(
        cli,
        "中文原始文件、校验、越界、取消、ZIP 内容、分享和内存边界通过",
      );
    }
    cap = false;
    size = content.length;
    await p.goto(base + "/?off#/codex-task/one");
    await open();
    assert.equal(await dialog.getByText(/下载/).count(), 0);
    assert(!state.requests.some((r) => r.includes(view)));
    assert(seen.filter((r) => r.ticket).length >= 8);
    assert.equal(aborted, 6);
    assert.deepEqual(errors, []);
    console.log("两类会话均已核对落盘文件及 ZIP 解压后的 SHA-256", digest);
  },
  (path, req, res, state) => {
    if (path.endsWith("/capabilities"))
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
          codexControl: true,
          fileRead: true,
          download: cap,
        },
        providers: {
          claude: { available: true, kinds: ["terminal"] },
          codex: { available: true, kinds: ["terminal", "codex"] },
        },
      };
    if (path === task)
      return {
        id: "one",
        revision: 1,
        attachment: view,
        status: "idle",
        activeTurnId: null,
        lastStoredTurnId: "turn",
        cwd,
        actions: ["send"],
        prompts: [],
        messages: [
          { id: "m", turnId: "turn", type: "agentMessage", text: markdown },
        ],
      };
    if (path === "/api/providers/dedicated" && req.method === "GET")
      return { sessions: [dedicated] };
    if (path === chat + "/history")
      return {
        session: dedicated,
        messages: [
          { id: "body", role: "assistant", kind: "text", content: markdown },
        ],
      };
    if (path.endsWith("/release")) return {};
    const stream = () => {
      res.writeHead(200, {
        "content-type": "application/octet-stream",
        "content-disposition":
          "attachment; filename*=UTF-8''" + encodeURIComponent(name),
      });
      if (mode === "held") {
        res.on("close", () => aborted++);
        res.write(content.subarray(0, 1024));
        return;
      }
      res.end(mode === "truncated" ? content.subarray(0, 10) : content);
    };
    if (path === url) {
      assert.equal(req.method, "GET");
      stream();
      return false;
    }
    if ([task + "/file", task + "/files", chat + "/files"].includes(path)) {
      let raw = "";
      req.on("data", (b) => (raw += b));
      req.on("end", () => {
        const data = JSON.parse(raw);
        assert.equal(data.expectedRoot, cwd);
        if (path.startsWith(task)) {
          assert.equal(data.attachment, view);
          assert.equal(req.headers["x-jmux-view"], view);
        }
        if (data.kind !== "file") {
          res.end(
            JSON.stringify({
              entries: [{ name: "根目录.txt", kind: "file" }],
              hasMore: false,
            }),
          );
          return;
        }
        if (data.path.endsWith("outside.apk")) {
          res.writeHead(404).end();
          return;
        }
        assert.equal(data.path, file);
        seen.push(data);
        if (!data.download) {
          if (size !== undefined) res.setHeader("x-jmux-download-size", size);
          res.end(JSON.stringify({ previewUnavailable: true }));
          return;
        }
        assert(cap);
        if (data.ticket)
          res.end(
            JSON.stringify({
              url: mode === "wrong-name" ? url + "x" : url,
              size,
            }),
          );
        else stream();
      });
      return false;
    }
  },
);
