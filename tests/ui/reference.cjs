const { chromium } = require("playwright"),
  fs = require("node:fs"),
  assert = require("node:assert/strict");
assert.deepEqual(
  Object.keys(require("node:os").networkInterfaces()).filter((x) => x !== "lo"),
  [],
);
const full = process.env.JMUX_SCOPE === "all";
const timestamp = "2026-12-19T08:00:00Z",
  id = "00000000-0000-4000-8000-000000000001";
const task = {
  id,
  title: "检查导航",
  cwd: "/demo/alpha",
  projectId: "alpha",
  status: "READY",
  updatedAt: Date.parse(timestamp),
};
const sessions = ["WAIT", "RUN", "READY"].map((status, i) => ({
  id: `s${i}`,
  title: ["移动端适配", "构建检查", "整理文档"][i],
  provider: i === 1 ? "codex" : "claude",
  status,
  projectPath: task.cwd,
  branch: "main",
  generation: { pid: i + (full ? 10 : 1), startedAtMs: 100 },
  tmux: { sessionName: `demo${i}` },
  ...(full
    ? {
        tmux: {
          sessionName: `demo${i}`,
          socketPath: "/demo/test.sock",
          sessionId: "$1",
          windowId: "@1",
          paneId: `%${i}`,
        },
        activeForegroundProcess: "claude",
        lineageVerified: true,
        transcriptAvailable: true,
        transcript: "verified",
        windowSize: { cols: 80, rows: 24 },
      }
    : {}),
  updatedAt: timestamp,
  summary: "",
  pendingPrompt: null,
}));
const origin = "http://127.0.0.1:19741";
async function capture(browser, u, theme, bad) {
  const key = `${u}-${theme}-${bad ? "error" : "normal"}`,
    actions = ["打开"],
    errors = [];
  const page = await browser.newPage({
    viewport: { width: 390, height: 844 },
    deviceScaleFactor: 1,
    locale: "zh-CN",
    timezoneId: "UTC",
    colorScheme: theme,
    serviceWorkers: "block",
    hasTouch: true,
    isMobile: true,
  });
  page.setDefaultTimeout(5000);
  try {
    await page.clock.setFixedTime(new Date(timestamp));
    await page.addInitScript(() =>
      localStorage.setItem("dodomux_locale", "zh"),
    );
    page.on("pageerror", (e) => errors.push(e.name));
    if (u === "U01" && bad)
      await page.addInitScript(() => delete window.PublicKeyCredential);
    let changed = false,
      seen = false;
    await page.routeWebSocket("**/*", (ws) => {
      if (full && u === "U11")
        ws.onMessage((raw) => {
          const m = JSON.parse(raw);
          if (m.type === "init")
            ws.send(
              JSON.stringify({ type: "output", data: "Error: read-only" }),
            );
          if (m.type === "pane.subscribe")
            ws.send(
              JSON.stringify({
                kind: "pane.output",
                output: "$ echo demo\ndemo",
              }),
            );
        });
    });
    await page.route("**/*", (route) => {
      const url = new URL(route.request().url()),
        p = url.pathname;
      if (url.origin !== origin) return route.abort();
      if (!p.startsWith("/api/")) {
        const path =
          "dist" + (p === "/" || p.startsWith("/session/") ? "/index.html" : p);
        return fs.existsSync(path) && fs.statSync(path).isFile()
          ? route.fulfill({ path })
          : route.abort();
      }
      const json = (data) => route.fulfill({ json: data });
      if (p === "/api/auth/status")
        return json({
          locale: "zh",
          envConfigured: true,
          authMode: "passkey",
          publicOrigin: origin,
          rpId: url.hostname,
          hasBoundDevices: bad,
          deviceCount: +bad,
          isAuthenticated: u !== "U01",
        });
      if (full) {
        const now = Date.parse(timestamp);
        if (p.endsWith("/detail"))
          return json({
            session: {
              ...sessions[0],
              title: "检查导航",
              status: "READY",
              cwd: task.cwd,
            },
            cliOutput: "$ echo demo\ndemo",
            hasMore: false,
            messages: [
              "检查导航",
              u === "U07"
                ? "**检查完成**\n\n```js\n" +
                  "const alpha = 1; ".repeat(10) +
                  "\n```"
                : "四个入口均可访问。",
            ].map((content, i) => ({
              id: String(i),
              role: i ? "assistant" : "user",
              kind: "text",
              content,
              timestamp,
            })),
          });
        if (p.endsWith("/files"))
          return json({
            entries: [{ kind: "file", name: "README.md" }],
            hasMore: false,
          });
        if (p.endsWith("/status"))
          return json({
            generatedAt: now,
            system: {
              uptimeSeconds: 3600,
              environment: "linux",
              cpu: { usagePercent: 25, cores: 4, loadAverage: [0.1, 0.2, 0.3] },
              memory: {
                usedPercent: 45,
                totalBytes: 10000,
                usedBytes: 4500,
                availableBytes: 5500,
              },
              network: null,
              disks: [
                {
                  id: "home",
                  usedPercent: 12,
                  totalBytes: 10000,
                  usedBytes: 1200,
                  freeBytes: 8800,
                },
              ],
            },
            quotas: {
              claude: {
                provider: "claude",
                state: "disabled",
                windows: [],
                capture: "off",
              },
              codex: {
                provider: "codex",
                state: "ok",
                capturedAt: now,
                windows: [
                  {
                    id: "primary",
                    windowMinutes: 300,
                    usedPercent: 40,
                    resetsAt: now + 3600000,
                  },
                ],
              },
            },
          });
        if (p.endsWith("/devices"))
          return json({
            devices: [{ id: "a", deviceName: "Demo", lastUsedAt: now }],
          });
        if (p.endsWith("/user")) return json({ credentialId: "a" });
        if (p.endsWith("/claude-quota"))
          return json({ claude: { capture: "off" } });
        if (p.endsWith("/notification-preferences"))
          return json({
            preferences: { events: { stop: false }, channels: {} },
            delivery: { enabled: false },
          });
      }
      if (p.endsWith("/status"))
        return route.fulfill({ status: 503, json: {} });
      if (p.endsWith("/sessions")) {
        seen = changed;
        return json({
          tmuxRuntime: "host",
          discovery: changed ? "unavailable" : "ok",
          sessions: changed ? [] : sessions,
        });
      }
      if (p.endsWith("/codex-tasks")) return json({ tasks: [task] });
      if (p.endsWith("/catalog"))
        return bad
          ? route.fulfill({ status: 503, json: {} })
          : json({
              tasks: [
                task,
                {
                  ...task,
                  id: id.slice(0, -1) + "2",
                  title: "整理文档",
                  unloaded: true,
                },
              ],
              projects: { alpha: "Alpha" },
              nextCursor: null,
            });
      if (p.endsWith("/" + id)) {
        seen = changed;
        return json({
          task: { ...task, status: changed ? "RUN" : "READY" },
          attachment: "demo",
          activeTurnId: changed ? "second" : null,
          lastStoredTurnId: "first",
          prompts:
            u === "U10"
              ? [
                  {
                    kind: "command",
                    token: "request",
                    choices: ["accept", "decline"],
                    description: "echo demo",
                  },
                ]
              : [],
          nextCursor: null,
          messages: ["检查导航", "四个入口均可访问。"].map((content, i) => ({
            id: String(i),
            role: i ? "assistant" : "user",
            kind: "text",
            content,
            timestamp,
          })),
        });
      }
      return json({ models: [], skills: [] });
    });
    await page.goto(
      origin +
        "/" +
        ({
          U05: "session/s0",
          U07: "session/s0",
          U11: "session/s0?tab=terminal",
          U08: "#/codex/" + id,
          U09: "#/codex/" + id,
          U10: "#/codex/" + id,
          U12: "#/new",
          U13: "#/status",
          U14: "#/settings",
          U04: "#/codex",
          U06: "#/codex/" + id,
        }[u] || ""),
    );
    await page.locator("button").first().waitFor();
    if (full) {
      if (u === "U11")
        await page
          .getByText(/echo demo/)
          .first()
          .waitFor();
      if (u === "U08")
        await page
          .locator("textarea:visible")
          .first()
          .fill("检查导航\nverify layout");
      if (u === "U09") {
        await page.locator("textarea:visible").first().waitFor();
        await page
          .locator("button[aria-haspopup=dialog]")
          .filter({ visible: true })
          .evaluateAll((els) =>
            els.find((el) => /文件/.test(el.ariaLabel))?.click(),
          );
        await page.getByText("README.md", { exact: false }).first().waitFor();
      }
      if (u === "U10") await page.getByText("echo demo").first().waitFor();
      if (u === "U05" || u === "U07")
        await page
          .getByText(/四个入口均可访问|检查完成/)
          .first()
          .waitFor();
    }
    if (u === "U01" && bad) {
      await page
        .locator("button")
        .filter({ hasText: /使用 Passkey/ })
        .last()
        .click();
      await page.waitForTimeout(300);
      actions.push("禁用凭据后登录");
    }
    if (u === "U03" || u === "U04")
      await page
        .getByText(u === "U03" ? "移动端适配" : "检查导航")
        .first()
        .waitFor();
    if (u === "U04") {
      if (!bad) await page.getByText("整理文档").first().waitFor();
      actions.push(bad ? "目录503" : "活动与目录重复");
    }
    if (u === "U06") await page.locator("textarea:visible").first().waitFor();
    if (bad && (u === "U03" || u === "U06")) {
      if (u === "U06")
        await page.locator("textarea:visible").first().fill("待复核");
      changed = true;
      actions.push(u === "U03" ? "刷新返回发现不可用" : "输入后轮询换轮");
      await page.evaluate(() =>
        document.dispatchEvent(new Event("visibilitychange")),
      );
      for (let i = 0; !seen && i < 35; i++) await page.waitForTimeout(100);
      assert(seen);
    }
    await page.waitForTimeout(500);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all(
        [...document.images].map((i) => i.decode().catch(() => {})),
      );
    });
    assert.deepEqual(errors, []);
    const boxes = await page.evaluate((u) => {
      const rect = (el) => {
        if (!el) return;
        const { x, y, width, height } = el.getBoundingClientRect();
        return [x, y, width, height];
      };
      const card =
        u === "U01"
          ? document.querySelectorAll("main section")[1]
          : u === "U03"
            ? document.querySelector("[role=button]")
            : u === "U04"
              ? [...document.querySelectorAll("button")].find((el) =>
                  el.textContent.includes("检查导航"),
                )
              : null;
      const icon = document.querySelector("nav button span,nav a span");
      const bubble =
        u === "U06"
          ? [...document.querySelectorAll("body *")].find(
              (el) =>
                el.textContent.includes("检查导航") &&
                el.offsetWidth < 200 &&
                el.offsetHeight > 50,
            )
          : null;
      const cards = [
        ...document.querySelectorAll(u === "U03" ? "[role=button]" : "button"),
      ].filter((e) => e.offsetWidth >= 340 && e.offsetHeight > 100);
      return {
        header: rect(document.querySelector("header")),
        card: rect(card),
        nav: rect(document.querySelector("nav")),
        icon: rect(icon),
        bubble: rect(bubble),
        composer: rect(document.querySelector("form:has(textarea)")),
        next: rect(cards[1]),
      };
    }, u);
    fs.writeFileSync(`/output/${key}.json`, JSON.stringify(boxes));
    await page.screenshot({
      path: `/output/${key}.png`,
      animations: "disabled",
    });
    console.log(key, actions.join("→"));
  } finally {
    await page.close();
  }
}
(async () => {
  const browser = await chromium.launch({
    executablePath: "/browser/chrome-linux64/chrome",
  });
  try {
    console.log(browser.version());
    if (full) {
      for (const i of [2, 5, 7, 8, 9, 10, 11, 12, 13, 14]) {
        const u = "U" + String(i).padStart(2, "0");
        try {
          await capture(browser, u, "light", false);
        } catch (e) {
          console.error(u, e.name, e.message.slice(0, 180));
          process.exitCode = 1;
        }
      }
      return;
    }
    for (const theme of ["light", "dark"])
      for (const u of ["U01", "U03", "U04", "U06"])
        for (const bad of [false, true]) await capture(browser, u, theme, bad);
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e.name, e.message.slice(0, 220));
  process.exitCode = 1;
});
