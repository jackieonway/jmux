import { run, bundle } from "./server.mjs";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
const out = process.env.JMUX_MATRIX;
if (out) {
  assert(path.isAbsolute(out));
  fs.mkdirSync(out, { mode: 0o700 });
}
const now = Date.parse("2026-12-19T08:00:00Z"),
  task = {
    id: "one",
    title: "检查导航",
    projectId: "alpha",
    cwd: "/demo/alpha",
    status: "idle",
  },
  msgs = [
    {
      type: "userMessage",
      id: "a",
      turnId: "first",
      content: [{ text: "检查导航" }],
    },
    {
      type: "agentMessage",
      id: "b",
      turnId: "first",
      text: "四个入口均可访问。",
    },
  ];
const scenes = [
  ["pair", "#pair-go"],
  ["list", "nav"],
  ["list", ".enter"],
  ["codex", ".task-card"],
  ["session/demo", ".timeline article"],
  ["codex-task/one", "[data-phase=live]"],
  ["session/demo", ".snippet"],
  ["codex-task/one", "[data-phase=live]"],
  ["codex-task/one", "[data-phase=live]"],
  ["codex-task/one", "[data-phase=live]"],
  ["terminal/demo", ".xterm"],
  ["new", "fieldset"],
  ["status", "#cpu"],
  ["settings", ".settings input"],
];
let u;
const primary = [390, 844];
const records = [];
await run(
  async ({ browser, base, state }) => {
    for (const [locale, colorScheme] of [
      ["zh-CN", "light"],
      ["zh-CN", "dark"],
      ["en-US", "light"],
      ["en-US", "dark"],
    ]) {
      const p = await browser.newPage({
        locale,
        colorScheme,
        timezoneId: "UTC",
        viewport: { width: 390, height: 844 },
        serviceWorkers: "block",
        isMobile: true,
        hasTouch: true,
        reducedMotion: "reduce",
      });
      p.setDefaultTimeout(4000);
      const errors = [];
      p.on("pageerror", (e) => errors.push(e.name));
      await p.clock.setFixedTime(now);
      await p.routeWebSocket("**/ws", (s) => {
        s.onMessage(() =>
          s.send(
            JSON.stringify({
              kind: "task.snapshot",
              threadId: "one",
              revision: 1,
            }),
          ),
        );
        s.send(
          JSON.stringify({
            type: "server_hello",
            protocolVersion: 2,
            bootId: "demo",
          }),
        );
      });
      await p.routeWebSocket("**/shell", (s) =>
        s.onMessage(() => {
          s.send(JSON.stringify({ type: "ready", shellProtocolVersion: 1 }));
          s.send(JSON.stringify({ type: "output", data: "$ echo demo\ndemo" }));
        }),
      );
      for (const [i, [route, selector]] of scenes.entries()) {
        u = "U" + String(i + 1).padStart(2, "0");
        console.log(u, locale, colorScheme);
        await p.setViewportSize({ width: 390, height: 844 });
        await p.goto(base + "/?screen=" + u + "#/" + route);
        await p.locator(selector).first().waitFor();
        if (u === "U08")
          await p.locator("textarea").fill("检查导航\nverify layout");
        if (["U09", "U10"].includes(u)) {
          const trigger =
            u === "U09"
              ? p.getByRole("button", { name: /^(文件|Files)$/ })
              : p.locator(".pending");
          for (const action of ["Escape", "close", "back", "keep"]) {
            await trigger.focus();
            await p.keyboard.press("Enter");
            await p.locator("dialog").waitFor();
            if (u === "U09") await p.locator("dialog .file").first().waitFor();
            if (action === "keep") break;
            if (action === "Escape") await p.keyboard.press("Escape");
            else if (action === "back") await p.goBack();
            else
              await p.getByRole("button", { name: /^(关闭|Close)$/ }).click();
            await p.locator("dialog").waitFor({ state: "detached" });
            assert(
              await trigger.evaluate((el) => el === document.activeElement),
              "弹层归还焦点 " + action,
            );
          }
        }
        await p.evaluate(() => document.fonts.ready);
        for (const [width, height] of [
          primary,
          ...((locale === "zh-CN" && colorScheme === "light") ||
          (locale === "en-US" && colorScheme === "dark")
            ? [
                [320, 640],
                [375, 720],
                [430, 900],
                [768, 1024],
                [844, 390],
              ]
            : []),
        ]) {
          await p.setViewportSize({ width, height });
          await p.waitForTimeout(80);
          if (
            out &&
            width === 390 &&
            locale === "zh-CN" &&
            colorScheme === "light"
          )
            await p.screenshot({ path: path.join(out, u + ".png") });
          const result = await p.evaluate(() => {
            const visible = (el) => el.getClientRects().length;
            const problems = [];
            for (const el of document.querySelectorAll(
              "html,body,.frame,.screen,.detail,main,dialog,footer,nav,.composer,.card,.top",
            ))
              if (visible(el) && el.scrollWidth > el.clientWidth + 1)
                problems.push(el.className || el.tagName);
            for (const el of document.querySelectorAll("button"))
              if (
                visible(el) &&
                !el.textContent.trim() &&
                !el.getAttribute("aria-label")
              )
                problems.push("无名称按钮");
            if (
              document.querySelector(
                ".timeline[aria-live],.timeline [aria-live],.timeline[role=log]",
              )
            )
              problems.push("逐字播报");
            for (const el of document.querySelectorAll(
              "dialog,.screen,main,.pair",
            ))
              if (visible(el) && el.scrollHeight > el.clientHeight + 1) {
                const old = el.scrollTop;
                el.scrollTop = el.scrollHeight;
                if (el.scrollTop + el.clientHeight + 2 < el.scrollHeight)
                  problems.push("无法到底" + el.className);
                el.scrollTop = old;
              }
            const nav = document.querySelector("nav"),
              screen = document.querySelector(".screen:not([hidden])");
            if (
              nav &&
              screen &&
              screen.getBoundingClientRect().bottom >
                nav.getBoundingClientRect().top + 1
            )
              problems.push("底栏覆盖");
            const bar = document.querySelector("footer"),
              list = document.querySelector(".timeline:not([hidden])");
            if (
              bar &&
              list &&
              list.getBoundingClientRect().bottom >
                bar.getBoundingClientRect().top + 1
            )
              problems.push("输入器覆盖");
            return problems;
          });
          assert.deepEqual(result, [], `${u} ${width}: ${result.join(",")}`);
          records.push([u, locale, colorScheme, width, height]);
        }
        await p.addStyleTag({
          content:
            "body,button,input,select,textarea{font-size:20px!important}",
        });
        assert(
          await p.evaluate(
            () => document.documentElement.scrollWidth <= innerWidth,
          ),
        );
        assert.deepEqual(errors, []);
      }
      await p.close();
    }
    assert.equal(records.filter((r) => r[3] === 390).length, 56);
    if (out)
      fs.writeFileSync(
        path.join(out, "matrix.json"),
        JSON.stringify(
          { revision: bundle.revision, browser: browser.version(), records },
          null,
          2,
        ),
      );
    console.log(
      "布局矩阵通过",
      records.length,
      bundle.revision,
      browser.version(),
    );
  },
  (url, req, res, state) => {
    if (url.endsWith("auth/status"))
      return { isAuthenticated: u !== "U01", user: { id: 1 } };
    if (url.endsWith("capabilities"))
      return {
        assetRevision: state.revision,
        protocolVersion: 2,
        bootId: "demo",
        serverVersion: bundle.version,
        capabilities: {
          taskWrite: true,
          approval: true,
          preferences: true,
          terminalWrite: true,
        },
      };
    if (url.endsWith("/sessions"))
      return {
        sessions: ["WAIT", "RUN", "READY"].map((status, i) => ({
          id: "s" + i,
          title: ["移动端适配", "构建检查", "整理文档"][i],
          provider: i === 1 ? "codex" : "claude",
          status,
          projectPath: task.cwd,
          branch: "main",
        })),
      };
    if (url.endsWith("/dedicated")) return { sessions: [] };
    if (url.endsWith("/catalog") || url.endsWith("/codex-tasks"))
      return { tasks: [task] };
    if (url.endsWith("/detail"))
      return {
        session: {
          id: "demo",
          title: "检查导航",
          provider: "claude",
          tmux: { paneId: "demo" },
          generation: { pid: 1 },
          transcript: "verified",
          transcriptAvailable: true,
        },
        messages: [
          { id: "a", kind: "text", role: "user", content: "检查导航" },
          {
            id: "b",
            kind: "text",
            role: "assistant",
            content:
              u === "U07"
                ? "**检查完成**\n\n```js\n" +
                  "const alpha = 1; ".repeat(10) +
                  "\n```"
                : "四个入口均可访问。",
          },
        ],
      };
    if (url.endsWith("/one"))
      return {
        ...task,
        attachment: "bound",
        messages: msgs,
        actions: ["send"],
        revision: 1,
        lastStoredTurnId: "first",
        activeTurnId: u === "U10" ? "first" : null,
        prompts:
          u === "U10"
            ? [
                {
                  kind: "approval",
                  token: "request",
                  choices: ["accept", "decline"],
                  description: "echo demo",
                },
              ]
            : [],
      };
    if (url.endsWith("/files"))
      return { entries: [{ kind: "file", name: "README.md" }] };
    if (url.endsWith("/release")) return {};
    if (url.endsWith("/status"))
      return {
        generatedAt: now,
        system: {
          environment: "linux",
          uptimeSeconds: 3600,
          cpu: { usagePercent: 25 },
          memory: { usedPercent: 45, usedBytes: 4500, totalBytes: 10000 },
          disks: [
            { id: "home", usedPercent: 12, usedBytes: 1200, totalBytes: 10000 },
          ],
        },
        quotas: {
          claude: { state: "disabled" },
          codex: {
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
      };
    if (url.endsWith("/devices"))
      return { devices: [{ id: "a", deviceName: "Demo", lastUsedAt: now }] };
    if (url.endsWith("/user")) return { credentialId: "a" };
    if (url.endsWith("/claude-quota")) return { claude: { capture: "off" } };
    if (url.endsWith("/notification-preferences"))
      return {
        delivery: { enabled: false },
        preferences: { events: { stop: false } },
      };
  },
);
