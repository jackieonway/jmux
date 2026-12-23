import { run } from "./server.mjs";
import assert from "node:assert/strict";
const baseTask = {
  id: "live",
  title: "同名",
  projectId: "alpha",
  cwd: "/demo/alpha",
  status: "active",
};
let failure = true,
  late = false;
await run(
  async ({ browser, base, state }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
    });
    page.setDefaultTimeout(4000);
    await page.goto(base + "/#/codex");
    const live = page.locator("[data-id=live]");
    await live.waitFor();
    await page.locator(".notice").waitFor();
    assert.equal(await live.count(), 1);
    if (process.env.JMUX_REVIEW)
      await page.screenshot({
        path: process.env.JMUX_REVIEW + "/U04-failure.png",
      });
    failure = false;
    await page.locator(".notice").click();
    await page.locator("[data-id=other]").waitFor();
    assert.equal(await page.locator(".project").count(), 2);
    assert.equal(await live.count(), 1);
    assert.equal(
      await live.locator(".badge").getAttribute("data-state"),
      "run",
    );
    await page.getByText("更多活动项").click();
    await page.locator("[data-id=wait]").waitFor();
    await page.getByText("更多目录项").click();
    await page.locator("[data-id=orphan]").waitFor();
    assert.equal(await page.locator(".project").count(), 3);
    assert.equal(await page.locator("[data-id=other]").count(), 1);
    assert.equal(
      await page.locator("[data-id=orphan] .badge").getAttribute("data-state"),
      "unknown",
    );
    assert.deepEqual(
      await page
        .locator(".project")
        .first()
        .locator("[data-id]")
        .evaluateAll((els) => els.map((e) => e.dataset.id)),
      ["wait", "live", "newer", "older", "missing1", "missing2"],
    );
    await page.fill("input", "同名");
    assert.equal(await page.locator(".task-card").count(), 2);
    assert.equal(
      await page.locator(".chips button").first().textContent(),
      "全部 2",
    );
    await page.fill("input", "");
    late = true;
    const btn = page.locator(".codex header button");
    const pending = page.waitForRequest((r) => r.url().endsWith("/catalog"));
    await btn.click();
    await pending;
    late = false;
    await btn.click();
    await page.waitForTimeout(500);
    assert.equal(await page.locator("[data-id=stale]").count(), 0);
    assert(
      !state.requests.some(
        (url) =>
          url.startsWith("/api/jmux/codex-tasks/") &&
          !url.startsWith("/api/jmux/codex-tasks/catalog"),
      ),
    );
    assert.deepEqual(state.writes, []);
    assert(
      state.requests.includes("/api/jmux/codex-tasks/catalog?cursor=c%2B2"),
    );
    assert(state.requests.includes("/api/jmux/codex-tasks?cursor=a1"));
    await live.click();
    await page.locator("[data-route=codex-task][data-target=live]").waitFor();
    console.log("双游标、竞态、分组、状态排序、降级及零恢复/写入通过");
  },
  (path, req, res) => {
    const more = req.url.includes("?");
    if (path === "/api/jmux/codex-tasks")
      return more
        ? {
            tasks: [
              baseTask,
              { ...baseTask, id: "wait", title: "确认", status: "WAIT" },
            ],
          }
        : { tasks: [baseTask], nextCursor: "a1" };
    if (path === "/api/jmux/codex-tasks/catalog") {
      if (failure) {
        res.writeHead(503);
        res.end();
        return false;
      }
      if (late) {
        setTimeout(() => {
          res.end(JSON.stringify({ tasks: [{ id: "stale" }] }));
        }, 300);
        return false;
      }
      const other = {
        ...baseTask,
        id: "other",
        projectId: "beta",
        status: "idle",
      };
      return more
        ? { tasks: [other, { id: "orphan", status: "unrecognized" }] }
        : {
            tasks: [
              other,
              { ...baseTask, status: "idle" },
              ...["older", "missing1", "newer", "missing2"].map((id, i) => ({
                id,
                title: id,
                status: "idle",
                projectId: "alpha",
                updatedAt: i % 2 === 0 ? i + 1 : undefined,
              })),
            ],
            nextCursor: "c+2",
          };
    }
  },
);
