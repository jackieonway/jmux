import assert from "node:assert/strict";
import { run } from "./server.mjs";
export const sessions = ["WAIT", "RUN", "READY"].map((status, i) => ({
  id: `s${i}`,
  title: ["移动端适配", "构建检查", "整理文档"][i],
  provider: i === 1 ? "codex" : "claude",
  status,
  projectPath: "/demo/alpha",
  branch: "main",
}));
let failed = false,
  count = 0;
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      hasTouch: true,
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
    });
    p.setDefaultTimeout(4000);
    await p.goto(base + "/#/list");
    const cards = p.locator(".terminal-session"),
      first = cards.first();
    await first.waitFor();
    assert.equal(await cards.count(), 4);
    const chips = p.locator(".chips button");
    const counts = async () =>
      (await chips.allTextContents()).map((x) => +x.split(" ").at(-1));
    assert.deepEqual(await counts(), [4, 1, 1, 1]);
    const search = p.locator("input");
    await search.fill("claude");
    assert.deepEqual(await counts(), [2, 1, 0, 1]);
    await chips.nth(1).click();
    assert.equal(await cards.count(), 1);
    await search.fill("none");
    assert.deepEqual(await counts(), [0, 0, 0, 0]);
    await search.fill("");
    await chips.first().click();
    const gesture = async (i, x, y) => {
      await cards.nth(i).evaluate(
        (el, [dx, dy]) => {
          const send = (type, x, y) => {
            const point = new Touch({
              identifier: 0,
              target: el,
              clientX: x,
              clientY: y,
            });
            el.dispatchEvent(
              new TouchEvent(type, {
                bubbles: true,
                touches: [point],
                changedTouches: [point],
              }),
            );
          };
          send("touchstart", 200, 300);
          send("touchend", 200 + dx, 300 + dy);
        },
        [x, y],
      );
      await p.waitForTimeout(380);
    };
    await gesture(0, -90, 6);
    const modal = p.getByRole("dialog", { name: "会话操作" });
    await modal.waitFor();
    const rect = await first.boundingBox();
    assert(rect && rect.x < 26 && rect.width > 340, "操作层不得挤压终端卡片");
    await p.keyboard.press("Escape");
    await modal.waitFor({state:"hidden"});
    await gesture(1, -5, 110);
    assert(count >= 2);
    const more = first.getByRole("button", {name:"更多操作"});
    await more.click();
    await modal.getByRole("button", {name:"关闭"}).click();
    assert(await more.evaluate(el => el === document.activeElement));
    assert(p.url().endsWith("#/list"));
    assert.equal(await p.getByText(/结束|写入/).count(), 0);
    failed = true;
    await p.locator(".scope button").click();
    await p.locator("[role=alert]").waitFor();
    assert.equal(await cards.count(), 4);
    assert(
      await p.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    if (process.env.JMUX_REVIEW)
      await p.screenshot({
        path: process.env.JMUX_REVIEW + "/U03-failure.png",
      });
    failed = false;
    await p.locator("[role=alert]").click();
    await p.locator("[role=alert]").waitFor({ state: "hidden" });
    await first.locator(".enter").click();
    await p.locator("[data-route=session][data-target=s0]").waitFor();
    await p.goBack();
    await cards.last().locator(".enter").click();
    await p.locator("[data-route=dedicated][data-target=s0]").waitFor();
    assert.deepEqual(state.writes, []);
    console.log(
      "共享与专用同 ID、范围计数、长标题、合成手势、失败保留与路由通过",
    );
  },
  (path, req, res, state) => {
    if (path === "/api/jmux/capabilities")
      return {
        bootId: "demo",
        assetRevision: state.revision,
        protocolVersion: 2,
        capabilities: { terminalWrite: true },
      };
    if (path === "/api/providers/dedicated")
      return {
        sessions: [{ id: "s0", provider: "codex", title: "测试".repeat(80) }],
      };
    if (path === "/api/jmux/sessions") {
      count++;
      if (failed) {
        res.writeHead(503);
        res.end();
        return false;
      }
      return { sessions, discovery: "ok" };
    }
  },
);
