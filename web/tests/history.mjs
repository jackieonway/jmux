import fs from "node:fs";
import assert from "node:assert/strict";
import { run } from "./server.mjs";
const text = (id, content) => ({
  id,
  content,
  role: "assistant",
  kind: "text",
});
const code = "abcdef".repeat(100);
let release,
  generation = 1;
const sent = [];
const rows = [
  text(
    "raw",
    `<script>window.bad=true</script>\n\n[bad](javascript:alert(1)) ![x](https://invalid.example/x)\n\n\x60\x60\x60js\n${code}\n\x60\x60\x60\n\n|a|b|\n|---|---|\n|${code}|1|`,
  ),
  { id: "secret", kind: "thinking", content: "private-reasoning" },
  {
    id: "tool",
    kind: "tool",
    toolName: "Tool",
    toolSummary: "abc".repeat(150),
    toolInput: "never-show",
    toolResult: { content: "never-show" },
  },
  { ...text("broken", "保留正文"), userImages: [{ index: 0 }] },
  ...Array.from({ length: 40 }, (_, i) => text("m" + i, "消息 " + i)),
];
await run(
  async ({ browser, base, state }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
      permissions: ["clipboard-read", "clipboard-write"],
    });
    page.setDefaultTimeout(4500);
    page.on("request", (r) => sent.push(r.url()));
    const frames = [];
    await page.routeWebSocket("**/shell", (socket) =>
      socket.onMessage((raw) => {
        frames.push(JSON.parse(raw));
        socket.send(JSON.stringify({ type: "ready", shellProtocolVersion: 1 }));
        socket.send(JSON.stringify({ type: "output", data: "mirror" }));
      }),
    );
    await page.clock.install();
    await page.goto(base + "/#/session/demo");
    const list = page.locator(".timeline");
    await list.waitFor();
    await page.getByText("图片不可用").waitFor();
    assert(await page.getByText("保留正文").isVisible());
    assert.equal(
      await page.locator("textarea,a,script:not([src]) + img").count(),
      0,
    );
    assert(!sent.some((s) => s.includes("invalid.example")));
    assert(!(await page.evaluate(() => window.bad)));
    assert(!/private-reasoning|never-show/.test(await page.content()));
    for (const sel of [".snippet pre", "table"])
      assert(
        await page
          .locator(sel)
          .evaluate(
            (e) => e.scrollWidth > e.clientWidth && e.clientWidth < 390,
          ),
      );
    assert(await list.evaluate((e) => e.scrollWidth === e.clientWidth));
    await page.locator("[data-entry=m10] .copy-message").click();
    assert.equal(
      await page.evaluate(() => navigator.clipboard.readText()),
      "消息 10",
    );
    await page.locator(".snippet button").click();
    assert.equal(
      await page.evaluate(() => navigator.clipboard.readText()),
      code + "\n",
    );
    await list.evaluate((e) => (e.scrollTop = 0));
    await page.waitForTimeout(120);
    const y = (sel) =>
      page.locator(sel).evaluate((e) => e.getBoundingClientRect().top);
    const first = "[data-entry=raw]";
    const before = await y(first);
    await page.locator(".older").click();
    await page.locator("[data-entry=old]").waitFor();
    assert(Math.abs(before - (await y(first))) < 2);
    await release();
    await page.locator("[data-entry=old] img").waitFor();
    await page.waitForTimeout(260);
    assert(Math.abs(before - (await y(first))) < 2);
    await page.locator("[data-entry=m10]").evaluate((e) => e.scrollIntoView());
    await page.waitForTimeout(150);
    const a = await y("[data-entry=m10]");
    await page.locator("summary").evaluate((e) => e.click());
    await page.waitForTimeout(180);
    assert(Math.abs(a - (await y("[data-entry=m10]"))) < 2);
    assert((await page.locator("details pre").innerText()).length <= 257);
    const modes = page.getByRole("group", { name: "会话视图" });
    await modes.getByRole("button", { name: "终端" }).click();
    await page.locator(".xterm").waitFor();
    await page.getByText("已连接", { exact: false }).first().waitFor();
    await page.locator(".xterm-helper-textarea").focus();
    await page.keyboard.type("x");
    await page.keyboard.press("Control+v");
    await page.setViewportSize({ width: 844, height: 390 });
    await page.waitForTimeout(140);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.waitForTimeout(180);
    await page.locator(".terminal-pane button").nth(1).click();
    assert.match(
      await page.evaluate(() => navigator.clipboard.readText()),
      /mirror/,
    );
    assert.deepEqual(
      frames.map((f) => f.type),
      ["init"],
    );
    assert.equal(frames[0].mode, "typed-attach");
    await modes.getByRole("button", { name: "对话" }).click();
    await list.waitFor();
    assert(Math.abs(a - (await y("[data-entry=m10]"))) < 2);
    rows.push(text("new", "新消息"));
    await page.clock.fastForward(5100);
    await page.locator(".latest").waitFor();
    assert(Math.abs(a - (await y("[data-entry=m10]"))) < 2);
    await page.locator(".latest").click();
    rows.push(text("last", "末条"));
    await page.clock.fastForward(5100);
    await page.getByText("末条").waitFor();
    assert(
      await list.evaluate(
        (el) => el.scrollHeight - el.scrollTop - el.clientHeight < 2,
      ),
    );
    generation++;
    await page.clock.fastForward(5100);
    await page.locator("[role=alert]").waitFor();
    assert.equal(await list.count(), 0);
    for (const [id, expected] of [
      ["empty", "暂无消息"],
      ["none", "无可验证转录"],
    ]) {
      await page.goto(base + "/#/session/" + id);
      await page.getByText(expected).waitFor();
    }
    assert.deepEqual(state.writes, []);
    console.log(
      "只读转录、空态、代码复制、表格、安全拒绝、分页、迟图、工具、终端切返、贴底与换代通过",
    );
  },
  (path, req, res) => {
    if (path.endsWith("/detail")) {
      const id = path.split("/")[4],
        before = req.url.includes("before=");
      return {
        session: {
          id,
          title: "演示",
          provider: "claude",
          generation: { pid: generation, startedAtMs: 1 },
          tmux: { paneId: "demo" },
          transcript: id === "none" ? "unavailable" : "verified",
          transcriptAvailable: id !== "none",
        },
        cliOutput: "mirror",
        messages:
          id === "demo"
            ? before
              ? [{ ...text("old", "旧页"), userImages: [{ index: 0 }] }]
              : rows
            : [],
        hasMore: id === "demo" && !before,
      };
    }
    if (path.includes("/message-images/old/")) {
      release = () => {
        res.setHeader("Content-Type", "image/png");
        res.end(
          fs.readFileSync(
            new URL("../public/icon-192.png", import.meta.url),
          ),
        );
      };
      return false;
    }
  },
);
