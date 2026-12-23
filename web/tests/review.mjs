// 离线候选界面采集。仅用于合成响应视觉评审；真实双端验收走 dual.sh。
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { bundle, dist } from "./server.mjs";
process.umask(0o077);
const root = process.env.JMUX_REVIEW;
assert(root && path.isAbsolute(root));
const out = path.join(root, "candidate");
fs.mkdirSync(out, { recursive: true });
const date = "2026-12-19T08:00:00Z",
  origin = "https://127.0.0.1:19741",
  id = "00000000-0000-4000-8000-000000000001";
const task = {
  id,
  title: "检查导航",
  cwd: "/demo/alpha",
  projectId: "alpha",
  status: "idle",
};
const sessions = ["WAIT", "RUN", "READY"].map((status, i) => ({
  id: `s${i}`,
  title: ["移动端适配", "构建检查", "整理文档"][i],
  provider: i === 1 ? "codex" : "claude",
  status,
  projectPath: task.cwd,
  branch: "main",
}));
const viewport = { width: 390, height: 844 };
const videos = fs.mkdtempSync(path.join(os.tmpdir(), "jmux-g1-"));
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function capture(browser, u, theme, bad, demo = false) {
  const name = `${u}-${theme}-${bad ? "error" : "normal"}`;
  const page = await browser.newPage({
    viewport,
    deviceScaleFactor: 1,
    locale: "zh-CN",
    timezoneId: "UTC",
    colorScheme: theme,
    serviceWorkers: "block",
    hasTouch: true,
    isMobile: true,
    ...(demo ? { recordVideo: { dir: videos, size: viewport } } : {}),
  });
  const video = page.video();
  page.setDefaultTimeout(4500);
  let failure = bad && u === "U04",
    changed = false,
    socket;
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.name));
  try {
    await page.clock.setFixedTime(new Date(date));
    if (u === "U01" && bad)
      await page.addInitScript(() => delete window.PublicKeyCredential);
    if (u === "U01" && demo)
      await page.addInitScript(() => {
        navigator.credentials.get = async () => {
          throw new DOMException("", "NotAllowedError");
        };
      });
    await page.routeWebSocket("**/*", (ws) => {
      ws.onMessage((data) => {
        const frame = JSON.parse(data);
        if (frame.type === "task.subscribe") {
          socket = ws;
          ws.send(
            JSON.stringify({
              kind: "task.snapshot",
              threadId: id,
              revision: frame.revision,
            }),
          );
        }
      });
      ws.send(
        JSON.stringify({
          type: "server_hello",
          protocolVersion: 2,
          bootId: "demo",
        }),
      );
    });
    await page.route("**/*", (route) => {
      const url = new URL(route.request().url()),
        p = url.pathname;
      if (url.origin !== origin) return route.abort();
      const json = (data) => route.fulfill({ json: data });
      const file = bundle.files.find(
        (f) => f.path === (p === "/" ? "/index.html" : p),
      );
      if (file)
        return route.fulfill({
          path: new URL(file.path.slice(1), dist).pathname,
          contentType: file.mime,
        });
      if (p === "/api/auth/status")
        return json({
          isAuthenticated: u !== "U01",
          user: { id: 1 },
          deviceCount: +(bad || demo),
          hasBoundDevices: bad || demo,
        });
      if (p.endsWith("/login/options"))
        return json({ options: { challenge: "YWJj" } });
      if (p === "/api/jmux/capabilities")
        return json({
          assetRevision: bundle.revision,
          bootId: "demo",
          protocolVersion: 2,
          capabilities: { taskWrite: true },
        });
      if (p.endsWith("/sessions"))
        return json({
          sessions: failure ? [] : sessions,
          discovery: failure ? "unavailable" : "ok",
        });
      if (p.endsWith("/codex-tasks")) return json({ tasks: [task] });
      if (p.endsWith("/catalog"))
        return failure
          ? route.fulfill({ status: 503, json: {} })
          : json(
              url.search
                ? {
                    tasks: [
                      {
                        ...task,
                        id: id.slice(0, -1) + "3",
                        title: "构建检查",
                        projectId: "beta",
                      },
                    ],
                  }
                : {
                    tasks: [
                      task,
                      { ...task, id: id.slice(0, -1) + "2", title: "整理文档" },
                    ],
                    nextCursor: demo ? "two" : null,
                  },
            );
      if (p.endsWith("/" + id))
        return json({
          ...task,
          attachment: "demo",
          revision: changed ? 2 : 1,
          status: changed ? "active" : "idle",
          activeTurnId: changed ? "second" : null,
          lastStoredTurnId: changed ? "second" : "first",
          prompts: [],
          actions: ["send"],
          messages: [
            {
              type: "userMessage",
              turnId: "first",
              id: "a",
              content: [{ text: "检查导航" }],
            },
            {
              type: "agentMessage",
              turnId: "first",
              id: "b",
              text: "四个入口均可访问。",
            },
          ],
        });
      if (p.endsWith("/release")) return json({});
      return route.abort();
    });
    const open =
      u === "U04" || (demo && u === "U06")
        ? "codex"
        : u === "U06"
          ? "codex-task/" + id
          : u === "U01"
            ? "pair"
            : "list";
    await page.goto(origin + "/#/" + open);
    if (u === "U01") {
      await page.locator("#pair-go").waitFor();
      if (bad) {
        assert(await page.isDisabled("#pair-go"));
        await page.getByText(/系统浏览器/).waitFor();
      }
      if (demo) {
        await pause(600);
        await page.locator(".modes button").last().click();
        await pause(800);
        await page.locator(".modes button").first().click();
        await pause(500);
        await page.click("#pair-go");
        await page.getByText(/取消/).waitFor();
        await pause(950);
        await page.addInitScript(() => delete window.PublicKeyCredential);
        await page.reload();
        await page.getByText(/系统浏览器/).waitFor();
      }
    }
    if (u === "U03") {
      await page.locator(".swipe").last().waitFor();
      assert.equal(await page.locator(".swipe").count(), 3);
      if (demo) {
        await pause(700);
        await page.fill("input", "构建");
        await pause(600);
        await page.fill("input", "");
        await page.locator(".chips button").nth(1).click();
        await pause(700);
        await page.locator(".chips button").first().click();
        await pause(500);
        const cdp = await page.context().newCDPSession(page);
        for (const x of [270, 240, 200, 150, 90]) {
          await cdp.send("Input.dispatchTouchEvent", {
            type: x === 270 ? "touchStart" : "touchMove",
            touchPoints: [{ x, y: 261 }],
          });
          await pause(55);
        }
        await cdp.send("Input.dispatchTouchEvent", {
          type: "touchEnd",
          touchPoints: [],
        });
        await page.locator(".action").waitFor();
        await pause(800);
        await page.locator(".enter").first().click();
      }
      if (bad || demo) {
        failure = true;
        await page.locator(".scope button").click();
        await page.locator("[role=alert]").waitFor();
        assert.equal(await page.locator(".swipe").count(), 3);
        if (demo) {
          await pause(900);
          failure = false;
          await page.locator("[role=alert]").click();
        }
      }
    }
    if (u === "U04") {
      await page.locator(".task-card").first().waitFor();
      if (bad) await page.locator(".notice").waitFor();
      else await page.getByText("整理文档").waitFor();
      if (demo) {
        await pause(600);
        await page.getByText("更多目录项").click();
        await page.getByText("beta", { exact: true }).waitFor();
        await pause(800);
        failure = true;
        await page.locator("header button").click();
        await page.locator(".notice").scrollIntoViewIfNeeded();
        await pause(900);
        failure = false;
        await page.locator(".notice").click();
        await pause(800);
        await page.locator(".task-card").first().click();
        await page.locator("[data-phase=live]").waitFor();
      }
    }
    if (u === "U06") {
      if (demo) {
        await page.fill("input", "导航");
        await pause(800);
        await page.locator(".task-card").click();
      }
      await page.locator("[data-phase=live]").waitFor();
      if (demo) await pause(800);
      if (bad || demo) {
        await page.fill("#msg", "待复核");
        if (demo) await pause(700);
        changed = true;
        socket.send(
          JSON.stringify({
            kind: "task.turn.started",
            threadId: id,
            revision: 2,
            turnId: "second",
          }),
        );
        await page.locator(".review button:enabled").waitFor();
        assert(await page.isDisabled("#send"));
        if (demo) {
          await pause(1000);
          await page.locator(".review button").click();
          assert(await page.isEnabled("#send"));
          await pause(800);
          await page.locator(".compact button").click();
          await page.locator(".task-card").waitFor();
          assert.equal(await page.inputValue("input"), "导航");
        }
      }
    }
    await pause(demo ? 1200 : 320);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map((i) => i.decode()));
    });
    assert.deepEqual(errors, []);
    if (!demo) {
      const boxes = await page.evaluate(() => {
        const rect = (el) => {
          if (!el) return;
          const { x, y, width, height } = el.getBoundingClientRect();
          return [x, y, width, height];
        };
        const q = (s) => rect(document.querySelector(s));
        return {
          header: q("header"),
          card: q(".host,.swipe,.task-card"),
          nav: q("nav"),
          icon: q("nav svg"),
          bubble: q(".mine"),
          composer: q(".composer"),
          next: rect(document.querySelectorAll(".swipe,.task-card")[1]),
        };
      });
      await page.screenshot({
        path: path.join(out, name + ".png"),
        animations: "disabled",
      });
      fs.writeFileSync(path.join(out, name + ".json"), JSON.stringify(boxes));
      console.log(name, boxes.card?.[1] ?? boxes.composer?.[1]);
    }
  } finally {
    await page.context().close();
  }
  if (video) {
    await video.saveAs(path.join(out, u + ".webm"));
    console.log(u, "已录制合成交互");
  }
}
let browser;
try {
  browser = await chromium.launch({
    executablePath: chromium.executablePath(),
  });
  console.log(browser.version(), bundle.revision);
  for (const u of ["U01", "U03", "U04", "U06"]) {
    if (process.argv.includes("--demo"))
      await capture(browser, u, "light", false, true);
    else
      for (const theme of ["light", "dark"])
        for (const bad of [false, true]) await capture(browser, u, theme, bad);
  }
} finally {
  await browser?.close();
  fs.rmSync(videos, { recursive: true });
}
