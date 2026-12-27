import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run } from "./server.mjs";

const preview = process.env.JMUX_PREVIEW_DIR;
const now = Date.UTC(2026, 11, 27, 12);
const usage = (used, total) => ({
  usedBytes: used * 2 ** 30,
  totalBytes: total * 2 ** 30,
  usedPercent: 100 * used / total,
});
let disks;

await run(async ({ browser, base, state }) => {
  for (const [width, height] of [[390, 844], [320, 720], [844, 390]]) {
    disks = [
      { id: "C:", ...usage(120, 240) },
      { id: "D:", ...usage(150, 500) },
      { id: "E:" }, // 无介质
      { id: "Y:" }, // 查询未返回
      { id: "Z:", ...usage(380, 400) },
    ];
    const page = await browser.newPage({
      viewport: { width, height }, locale: "zh-CN", timezoneId: "UTC", hasTouch: true,
    });
    page.setDefaultTimeout(5000);
    await page.clock.install({ time: now });
    await page.goto(base + "/#/status");
    const main = page.locator(".metrics");
    const headings = main.locator(".resources article[id^=disk] h2");
    const disk = (id) => main.locator(".resources article").filter({
      has: page.getByRole("heading", { name: "磁盘 · " + id, exact: true }),
    });
    const refresh = () => main.getByText("刷新", { exact: true }).click();
    await disk("Z:").waitFor();
    assert.deepEqual(await headings.allTextContents(), disks.map((d) => "磁盘 · " + d.id));
    assert.match(await disk("C:").innerText(), /120\.0 GiB \/ 240\.0 GiB/);
    assert.match(await disk("D:").innerText(), /30\.0%/);
    for (const id of ["E:", "Y:"]) {
      assert.equal(await disk(id).locator("strong").innerText(), "未知");
      assert.equal(await disk(id).locator("progress, p").count(), 0);
      assert.doesNotMatch(await disk(id).innerText(), /%|NaN|undefined/);
    }
    assert.match(await disk("Z:").innerText(), /临界/);
    assert.match(await main.locator("#memory").innerText(), /8\.0 GiB \/ 16\.0 GiB/);
    assert.match(await main.locator("#capacity").innerText(), /2 \/ 16/);
    assert.match(await main.innerText(), /↓ 1\.0 KiB\/s · ↑ 2\.0 KiB\/s/);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    assert(await main.locator(".resources article").evaluateAll((nodes) =>
      nodes.every((node) => node.scrollWidth <= node.clientWidth)));
    if (preview) {
      await mkdir(preview, { recursive: true });
      await page.screenshot({
        path: join(preview, `windows-disks-${width}x${height}.png`), animations: "disabled",
      });
    }
    await main.locator("button[data-state=error]").click();
    assert(await disk("Z:").evaluate((node) => document.activeElement === node));
    // D 移除，E 恢复，Z 仍能独立定位。仅刷新状态，不能借状态接口浏览文件。
    disks = [disks[0], { id: "E:", ...usage(0, 16) }, disks[4]];
    await refresh();
    await disk("E:").locator("progress").waitFor();
    assert.deepEqual(await headings.allTextContents(), ["磁盘 · C:", "磁盘 · E:", "磁盘 · Z:"]);
    assert.match(await disk("E:").innerText(), /0\.0 B \/ 16\.0 GiB/);
    await main.locator("button[data-state=error]").click();
    assert(await disk("Z:").evaluate((node) => document.activeElement === node));
    await page.close();
  }
  assert.equal(state.writes.length, 0);
  assert(!state.requests.some((url) => url.startsWith("/api/providers/fs/")));
  console.log("Windows 多盘状态、无介质和慢盘降级、盘符变化与告警定位通过");
}, (path, req, res, state) => {
  if (path === "/api/jmux/capabilities") return {
    platform: "windows", protocolVersion: 2, bootId: "fixture", assetRevision: state.revision,
    capabilities: { contractVersion: 1 },
  };
  if (path === "/api/jmux/status") return {
    generatedAt: now,
    system: {
      environment: "Windows x64", uptimeSeconds: 4000, cpu: { usagePercent: 20 },
      memory: usage(8, 16), disks,
      network: { rxBytesPerSecond: 1024, txBytesPerSecond: 2048 },
    },
    terminals: { active: 2, limit: 16, codex: true, claude: true },
  };
});
