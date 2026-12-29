import assert from "node:assert/strict";
import { run } from "./server.mjs";

await run(
  async ({ browser, base }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 360, height: 640 },
      hasTouch: true,
      isMobile: true,
      deviceScaleFactor: 3,
    });
    page.setDefaultTimeout(6000);
    const cdp = await page.context().newCDPSession(page);
    const touch = (type, y) =>
      cdp.send("Input.dispatchTouchEvent", {
        type,
        touchPoints: y ? [{ x: 162, y }] : [],
      });
    await page.goto(base + "/#/list");
    await page.locator(".terminal-list").waitFor();
    for (const tab of ["list", "settings", "codex", "status"]) {
      await page
        .locator("nav button")
        .nth(["list", "codex", "status", "settings"].indexOf(tab))
        .tap();
      const screen = page.locator(".screen." + tab);
      await screen.waitFor();
      await page.waitForFunction(
        () => document.scrollingElement.scrollHeight > innerHeight + 100,
      );
      assert.equal(await page.evaluate(() => scrollY), 0);
      await page.evaluate(() => {
        window.ended = false;
        document.addEventListener("scrollend", () => (window.ended = true), {
          once: true,
        });
      });
      await touch("touchStart", 490);
      for (let y = 470; y >= 200; y -= 18) {
        await touch("touchMove", y);
        await page.waitForTimeout(18);
      }
      await touch("touchEnd");
      await page.waitForFunction(() => window.ended && scrollY > 100);
      assert(
        await page
          .locator("nav")
          .evaluate(
            (el) =>
              Math.abs(el.getBoundingClientRect().bottom - innerHeight) < 1,
          ),
      );
    }
    await page.locator("nav button").first().tap();
    await page.waitForFunction(() => scrollY > 100);
    console.log("触屏终端、设置、Codex 项目、状态页滑动和底栏定位通过");
  },
  (path, req, res, state) => {
    if (path.endsWith("/capabilities"))
      return {
        bootId: "demo",
        protocolVersion: 2,
        platform: "windows",
        assetRevision: state.revision,
        capabilities: {
          terminalWrite: true,
          preferences: true,
          taskRead: true,
          codexControl: true,
        },
      };
    if (path === "/api/jmux/status")
      return {
        generatedAt: Date.now(),
        system: {
          disks: Array.from({ length: 12 }, (_, i) => ({
            id: "disk-" + i,
            usedPercent: 25,
            usedBytes: 1024,
            totalBytes: 4096,
          })),
        },
      };
    if (path === "/api/jmux/codex-tasks") return { tasks: [] };
    if (path === "/api/jmux/codex-tasks/catalog")
      return {
        tasks: Array.from({ length: 24 }, (_, i) => ({
          id: "task-" + i,
          title: "任务" + i,
          status: "notLoaded",
          cwd: "D:\\test",
        })),
      };
    if (path === "/api/providers/dedicated")
      return {
        sessions: Array.from({ length: 28 }, (_, i) => ({
          id: "s" + i,
          title: "测试终端" + i,
          provider: "codex",
          cwd: "D:\\test",
        })),
      };
  },
);
