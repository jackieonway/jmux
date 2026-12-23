import assert from "node:assert/strict";
import { run } from "./server.mjs";

const command = (id, command, extra = {}) => ({
  id, type: "commandExecution", turnId: "t", command, commandStatus: "completed", ...extra,
});
const rows = [
  command("a", "git status"),
  { id: "hidden", turnId: "t", type: "reasoning", summary: [], text: "private", content: [{ text: "private" }] },
  command("b", "npm test", { commandStatus: "failed", exitCode: 1, output: "用例未通过" }),
  command("c", "rg -n " + "long_path/".repeat(55), { commandStatus: "inProgress" }),
  { id: "r", turnId: "t", type: "reasoning", summary: ["检查失败的用例", "对照运行日志。"] },
  command("d", "pwd"),
  command("e", "ls", { turnId: "next" }),
  { id: "msg", turnId: "next", type: "agentMessage", text: "已定位失败原因。" },
];
const bash = (id, toolSummary) => ({ id, role: "assistant", kind: "tool", toolName: "Bash", toolSummary, toolResult: { content: "命令结果" } });
const claude = [
  { id: "thought", kind: "thinking", role: "assistant", content: "核对当前的工作目录。" },
  bash("first", "pwd"), bash("second", "ls"),
  { id: "read", role: "assistant", kind: "tool", toolName: "Read", toolSummary: "README.md" },
  bash("third", "git status"),
];
await run(async ({ browser, base }) => {
  const page = await browser.newPage({ locale: "zh-CN", viewport: { width: 360, height: 780 }, hasTouch: true });
  page.setDefaultTimeout(5000);
  let socket;
  await page.routeWebSocket("**/ws", ws => {
    socket = ws;
    ws.onMessage(raw => ws.send(JSON.stringify({ kind: "task.snapshot", revision: 1, threadId: JSON.parse(raw).threadId })));
    ws.send(JSON.stringify({ type: "server_hello", protocolVersion: 2, bootId: "demo" }));
  });
  await page.goto(base + "/#/codex-task/one");
  await page.locator("[data-phase=live]").waitFor();
  const commands = page.locator(".commands");
  const thought = page.locator(".thought");
  const group = commands.first();
  const title = group.locator(":scope > summary");
  assert.equal(await commands.count(), 3, "思考和不同轮次分隔命令组");
  assert.equal(await thought.count(), 1);
  assert(!/private/.test(await page.content()));
  assert.match(await title.innerText(), /3 条命令[\s\S]*运行中[\s\S]*1 失败/);
  assert.equal(await group.locator(".command-steps").isVisible(), false);
  await title.tap();
  const list = group.locator(".command-steps details");
  await list.nth(1).locator("summary").tap();
  await page.locator(".older").tap();
  await page.getByText("4 条命令").waitFor();
  assert.equal(await list.count(), 4, "分页拼接后去重");
  assert(await list.nth(2).locator("pre").isVisible(), "翻页后保留已展开的命令");
  assert.match(await list.nth(2).locator("pre").innerText(), /npm test[\s\S]*退出码 1[\s\S]*用例未通过/);
  assert.equal(await group.locator("pre:visible").count(), 1);
  assert(await page.locator(".timeline").evaluate(e => e.scrollWidth === e.clientWidth));
  assert.equal(await thought.locator(".thought-text").isVisible(), false);
  await thought.locator("summary").tap();
  assert.match(await thought.locator(".thought-text").innerText(), /检查失败的用例[\s\S]*对照运行日志/);
  const delta = (revision, summaryIndex, delta) => socket.send(JSON.stringify({
    kind: "task.summary.delta", threadId: "one", turnId: "next", itemId: "new", revision, summaryIndex, delta,
  }));
  delta(2, 0, "确认");
  delta(3, 0, "修改范围");
  delta(4, 1, "复查结果");
  await thought.last().locator("summary").filter({ hasText: "复查结果" }).waitFor();
  assert.equal(await thought.count(), 2);
  assert.equal(await thought.last().locator(".thought-text").textContent(), "确认修改范围\n\n复查结果");
  assert(await list.nth(2).locator("pre").isVisible(), "实时更新不重置展开状态");
  await page.goto(base + "/#/codex-task/long");
  await page.getByText("30 条命令").tap();
  await list.first().locator("summary").waitFor();
  await page.waitForTimeout(150);
  assert((await title.boundingBox()).y >= (await page.locator(".timeline").boundingBox()).y - 1, "展开长列表不能直接跳到末尾");
  await page.goto(base + "/#/dedicated/demo");
  await page.getByText("思考过程", { exact: true }).tap();
  assert.equal(await thought.locator(".thought-text").innerText(), claude[0].content);
  assert.equal(await commands.count(), 2);
  await title.tap();
  await list.first().locator("summary").tap();
  assert.match(await list.first().locator("pre").innerText(), /命令结果/);
  console.log("命令分组、逐条输出、分页去重、思考摘要增量和专用会话转录通过");
}, (path) => {
  if (path.endsWith("/one")) return { id: "one", title: "检查项目", revision: 1, attachment: "v", status: "active", activeTurnId: "next", lastStoredTurnId: "next", actions: [], prompts: [], messages: rows, nextCursor: "history" };
  if (path.endsWith("/long")) return { id: "long", revision: 1, attachment: "long", status: "idle", activeTurnId: null, lastStoredTurnId: "t", actions: [], prompts: [], messages: Array.from({ length: 30 }, (_, i) => command(String(i), `echo ${i}`)) };
  if (path.endsWith("/one/history")) return { messages: [command("old", "pwd"), rows[0]], nextCursor: null };
  if (path.endsWith("/dedicated")) return { sessions: [{ id: "demo", provider: "claude", claudeSessionId: "demo" }] };
  if (path.endsWith("/demo/history")) return { session: { id: "demo", provider: "claude", title: "示例" }, messages: claude };
  if (path.endsWith("/release")) return {};
});
