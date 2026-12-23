// 仅在私有网络命名空间内启动独立 CLI；模型只响应本测试的标记。
const fs = require("node:fs"),
  http = require("node:http"),
  os = require("node:os"),
  assert = require("node:assert/strict");
const { execFile, execFileSync } = require("node:child_process");
module.exports = async ({ home, env, listen, until }) => {
  assert.deepEqual(Object.keys(os.networkInterfaces()), ["lo"]);
  const socket = home + "/claude.sock",
    opts = {
      cwd: home,
      env: {
        ...env,
        CLAUDE_CONFIG_DIR: home + "/.claude",
        ANTHROPIC_API_KEY: "local-fixture-only",
        CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
        DISABLE_AUTOUPDATER: "1",
      },
    };
  const tmux = (...args) =>
    execFileSync("/usr/bin/tmux", ["-S", socket, "-f", "/dev/null", ...args], {
      ...opts,
      stdio: ["ignore", "pipe", "ignore"],
    }).toString();
  let pending,
    received = false;
  const port = await listen(
    http.createServer(async (req, res) => {
      let raw = "";
      for await (const data of req) raw += data;
      if (
        !req.url.startsWith("/v1/messages") ||
        !/(demo-first|demo-next|demo-line)/.test(raw)
      ) {
        res.writeHead(404).end();
        return;
      }
      if (raw.includes("demo-next")) {
        pending = res;
        return;
      }
      if (raw.includes("demo-line")) received = true;
      require("../../tests/claude-response.cjs")(res, JSON.parse(raw));
    }),
  );
  opts.env.ANTHROPIC_BASE_URL = "http://127.0.0.1:" + port;
  env.JMUX_TMUX_SOCKETS = JSON.stringify([{ path: socket }]);
  fs.symlinkSync("/usr/bin/tmux", home + "/tmux");
  const cli = execFileSync("which", ["claude"], opts).toString().trim();
  assert(/^\/[\w/.+-]+$/.test(cli));
  fs.writeFileSync(
    home + "/claude",
    `#!/bin/sh
export PATH='${opts.env.PATH.replaceAll("'", "'\\''")}' CLAUDE_CONFIG_DIR="$HOME/.claude" CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1
export ANTHROPIC_API_KEY=local-fixture-only ANTHROPIC_BASE_URL=http://127.0.0.1:${port}
IFS= read -r line || exit 1
/usr/bin/timeout 20s ${cli} "$@" --bare --strict-mcp-config --tools '' --model claude-sonnet-4-5 -p -- "$line" || exit 2
IFS= read -r done
`,
    { mode: 0o700 },
  );
  return async (page) => {
    const flags = [
      "--bare",
      "--strict-mcp-config",
      "--tools",
      "",
      "--model",
      "claude-sonnet-4-5",
      "--output-format",
      "stream-json",
      "--verbose",
    ];
    const { stdout } = await require("node:util").promisify(execFile)(
      cli,
      [...flags, "-p", "demo-first"],
      { ...opts, timeout: 20000 },
    );
    const session = stdout
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line))
      .find((v) => v.type === "result")?.session_id;
    assert(session);
    const frames = [];
    page.on("websocket", (ws) => {
      if (ws.url().endsWith("/shell"))
        ws.on("framesent", (e) => frames.push(JSON.parse(e.payload).type));
    });
    tmux(
      "new-session",
      "-d",
      "-s",
      "isolated",
      cli,
      ...flags,
      "--include-partial-messages",
      "--resume",
      session,
      "-p",
      "demo-next",
    );
    try {
      await until(() => !!pending);
      await page.reload();
      await page
        .locator(".enter")
        .filter({ hasText: "claude" })
        .first()
        .click();
      await page
        .locator(".timeline")
        .filter({ hasText: "demo-first" })
        .waitFor();
      assert.equal(await page.locator("#send").count(), 0);
      await page.getByRole("button", { name: "终端", exact: true }).click();
      await page
        .locator(".terminal-pane")
        .filter({ hasText: "已连接" })
        .waitFor();
      await page.locator(".xterm-helper-textarea").focus();
      await page.keyboard.type("no-input");
      await page.keyboard.press("Control+v");
      await page.setViewportSize({ width: 844, height: 390 });
      pending.writeHead(200, { "Content-Type": "text/event-stream" });
      const send = (type, data) =>
        pending.write(
          `event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`,
        );
      send("message_start", {
        message: {
          role: "assistant",
          id: "msg_local",
          type: "message",
          model: "claude-sonnet-4-5",
          usage: { input_tokens: 5, output_tokens: 1 },
          content: [],
          stop_reason: null,
        },
      });
      send("content_block_start", {
        index: 0,
        content_block: { type: "text", text: "" },
      });
      send("content_block_delta", {
        index: 0,
        delta: { type: "text_delta", text: "CLIVE42" },
      });
      await page.waitForFunction(() =>
        document
          .querySelector(".xterm-rows")
          ?.textContent.replace(/\s/g, "")
          .includes("CLIVE42"),
      );
      assert.deepEqual(frames, ["init"]);
      console.log(
        "真实 Claude CLI + 本地模型桩：独立 tmux 恢复历史、镜像增量与键盘粘贴旋转零写入通过",
      );
    } finally {
      tmux("kill-server");
      pending?.destroy();
    }
    await page.goto(new URL("/#/new", page.url()).href);
    await page.getByRole("button", { name: /Claude/ }).click();
    await page.getByLabel("名称").fill("demo");
    for (const name of ["创建专用会话", "确认创建", "终端", "连接", "Tab"]) {
      const b = page.getByRole("button", { name, exact: true });
      if (name === "Tab") await b.waitFor();
      else await b.click();
    }
    try {
      await page.keyboard.type("demo-line");
      await page.keyboard.press("Enter");
      await until(() => received);
      await page.waitForFunction(() =>
        document
          .querySelector(".xterm-rows")
          ?.textContent.includes("local-reply"),
      );
      console.log("真实 Claude 单行 PTY 适配器回显通过（非完整交互 TUI）");
    } finally {
      await page.keyboard.press("Enter");
      await until(() => !fs.readdirSync(home + "/.jmux/pty").length);
    }
  };
};
