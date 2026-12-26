import assert from "node:assert/strict";
import { run } from "./server.mjs";

const first = { id: "first", title: "归档甲", cwd: "/demo", status: "notLoaded" };
const second = { id: "second", title: "归档乙", cwd: "/demo", status: "notLoaded" };
let archived = [first, second], saved = [], actions = [];
await run(async ({ browser, base, state }) => {
  const page = await browser.newPage({ locale: "zh-CN", viewport: {width: 390, height: 844}, hasTouch: true });
  const button = name => page.getByRole("button", { name, exact: true });
  await page.goto(base + "/#/codex");
  const search = page.getByRole("searchbox");
  const before = await search.boundingBox();
  await button("已归档").click();
  assert.deepEqual(await search.boundingBox(), before, "归档切换不应移动搜索框");
  const row = title => page.locator(".task-swipe").filter({ hasText: title });
  await row(first.title).waitFor();
  await row(second.title).waitFor();
  assert(state.requests.includes("/api/jmux/codex-tasks/catalog?archived=true&cursor=more"));
  const open = title => row(title).getByRole("button", { name: "更多操作" }).click();
  await open(first.title);
  const sheet = await page.getByRole("dialog", {name:"会话操作"}).boundingBox();
  assert(sheet && sheet.height < 400 && sheet.y + sheet.height >= 843, "操作层紧凑并贴底");
  await button("恢复").click();
  await row(first.title).waitFor({ state: "detached" });
  await open(second.title);
  await button("删除").click();
  await button("取消").click();
  assert.deepEqual(actions, ["restore:first"]);
  await button("删除").click();
  await button("确认删除").click();
  await row(second.title).waitFor({ state: "detached" });
  await button("未归档").click();
  await row(first.title).waitFor();
  assert.equal(await row(second.title).count(), 0);
  assert.deepEqual(actions, ["restore:first", "delete:second"]);
  console.log("Codex 归档分页、恢复、删除确认与列表回流通过");
}, (path, req, res, server) => {
  if (path.endsWith("/capabilities")) return { protocolVersion: 2, bootId: "demo", assetRevision: server.revision, capabilities: { taskWrite: true } };
  if (path.endsWith("/catalog")) {
    const params = new URL(req.url, "http://localhost").searchParams;
    if (!params.has("archived")) return {tasks: saved};
    if (params.has("cursor")) return {tasks: archived.slice(1)};
    return {tasks: archived.slice(0, 1), nextCursor: archived.length > 1 ? "more" : null};
  }
  if (path.endsWith("/codex-tasks")) return {tasks: []};
  if (path.endsWith("/archived")) {
    assert.equal(req.method, "POST");
    (async () => {
      let body = ""; for await (const chunk of req) body += chunk;
      const {action} = JSON.parse(body), id = path.split("/").at(-2);
      actions.push(`${action}:${id}`);
      if (action === "restore") saved = archived.filter(row => row.id === id);
      archived = archived.filter(row => row.id !== id);
      res.end(JSON.stringify({ok: true}));
    })();
    return false;
  }
});
