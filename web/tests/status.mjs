import assert from "node:assert/strict";
import { run } from "./server.mjs";
const now = Date.UTC(2026, 11, 19, 12);
let sample = {
  generatedAt: now,
  system: {
    cpu: { usagePercent: 95 },
    memory: { usedBytes: 2 ** 30, totalBytes: 2 ** 31, usedPercent: 50 },
    disks: [{ id: "home", usedPercent: 25, usedBytes: 1024, totalBytes: 4096 }],
    network: { rxBytesPerSecond: 2048 },
    uptimeSeconds: 4000,
  },
  quotas: {
    claude: { state: "disabled" },
    codex: {
      state: "ok",
      capturedAt: now,
      windows: [
        {
          id: "primary",
          usedPercent: 102,
          windowMinutes: 300,
          resetsAt: now + 3600000,
        },
        { id: "secondary", windowMinutes: 10080, usedPercent: 20, resetsAt: now + 10000 },
      ],
    },
  },
};
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      timezoneId: "UTC",
      viewport: { width: 390, height: 844 },
    });
    p.setDefaultTimeout(3500);
    // 手机时间快了两小时，服务端的 5 小时窗口还有 1 小时才重置。
    await p.clock.install({ time: now + 7200000 });
    await p.clock.pauseAt(now + 7205000);
    await p.goto(base + "/#/status");
    const main = p.locator(".metrics");
    await p.locator("#cpu").waitFor();
    const text = () => main.innerText();
    for (const re of [
      /95.0%/,
      /临界/,
      /1.0 GiB \/ 2.0 GiB/,
      /1.0 KiB \/ 4.0 KiB/,
      /2.0 KiB\/s · ↑ 未知/,
      /1小时 6分 40秒/,
      /距重置 1小时/,
      /重置时间 · .*13:00:00/,
      /已用 102\.0%/,
      /剩余 0\.0%/,
      /Claude · 未启用/,
    ])
      assert.match(await text(), re);
    assert.equal(
      await p.locator("#memory progress").getAttribute("value"),
      "50",
    );
    assert.equal(
      await p.locator("#codex0 progress").getAttribute("value"),
      "100",
    );
    assert.equal(await p.locator("#codex0 h2").innerText(), "Codex · 5小时");
    assert.equal(await p.locator("#codex1 h2").innerText(), "Codex · 7天");
    assert.match(await p.locator("#codex1").innerText(), /剩余 80\.0%/);
    await main.locator("button[data-state=error]").click();
    assert.equal(await p.evaluate(() => document.activeElement.id), "codex0");
    await p.clock.fastForward(9000);
    assert.equal(await p.locator("#codex0 h2").innerText(), "Codex · 5小时");
    assert.match(await p.locator("#codex1").innerText(), /距重置 1秒/);
    await p.clock.fastForward(1000);
    assert.match(await p.locator("#codex1").innerText(), /等待新周期数据/);
    assert.doesNotMatch(await p.locator("#codex1").innerText(), /%|距重置|已用尽/);
    await p.clock.fastForward(53000);
    assert.match(await p.locator("#cpu").innerText(), /过期/);
    assert.equal(await main.locator("[data-state=run]").count(), 0);
    await p.clock.fastForward(900000);
    assert.equal(await main.locator("progress").count(), 0);
    assert.equal(await main.locator("[data-state=error]").count(), 0);
    sample = {
      generatedAt: await p.evaluate(() => Date.now()),
      system: {},
      quotas: { claude: { state: "waiting" } },
    };
    await p.getByText("刷新", { exact: true }).click();
    await p.getByText("Claude · 未知").waitFor();
    assert.doesNotMatch(await text(), /%|KiB|距重置|正常/);
    assert.equal(state.writes.length, 0);
    assert(!state.requests.some((r) => r.includes("claude-quota")));
    console.log(
      "固定 UTC：单位、百分比、最高告警定位、重置与过期、缺值和零授权写入通过",
    );
  },
  (path) => (path === "/api/jmux/status" ? sample : undefined),
);

let platform, failed;
const renderings = new Map();
await run(async ({ browser, base, state }) => {
  for (platform of ["windows", "linux", "wsl"]) {
    const page = await browser.newPage({
      locale: "zh-CN", timezoneId: "UTC", viewport: { width: 390, height: 844 },
    });
    page.setDefaultTimeout(5000);
    await page.clock.install({ time: now });
    const main = page.locator(".metrics");
    const refresh = () => main.getByText("刷新", { exact: true }).click();
    failed = false;
    sample = {
      generatedAt: now,
      system: {
        environment: platform, cpu: { usagePercent: 89.9 }, memory: { usedPercent: 90 },
        disks: [{ id: "work", usedPercent: 10 }], network: null,
      },
      terminals: { active: 0, limit: 16, codex: false, claude: false },
      quotas: { claude: { state: "disabled" }, codex: { state: "waiting" } },
    };
    await page.goto(base + "/#/status");
    await main.locator("#capacity").waitFor();
    const first = await main.innerText();
    assert.match(first, /↓ 未知 · ↑ 未知/);
    assert.match(first, /0 \/ 16/);
    assert.match(first, /Codex · 未找到\s+Claude · 未找到/);
    assert.match(await main.locator("#cpu").innerText(), /正常/);
    assert.match(await main.locator("#memory").innerText(), /临界/);
    const headings = await main.locator("h2").allTextContents();
    assert.deepEqual(headings, [
      "系统 · " + platform, "CPU", "内存", "磁盘 · work", "网络",
      "专用终端", "终端容量", "命令行工具", "配额窗口",
    ]);
    for (const active of [2, 16]) {
      sample.system.network = { rxBytesPerSecond: 1024, txBytesPerSecond: 1048576 };
      sample.terminals = { active, limit: 16, codex: true, claude: false };
      await refresh();
      await main.getByText(active + " / 16", { exact: true }).waitFor();
      const body = await main.innerText();
      assert.match(body, /↓ 1.0 KiB\/s · ↑ 1.0 MiB\/s/);
      assert.match(body, /Codex · 已检测到\s+Claude · 未找到/);
      const readings = await main.locator("article").allInnerTexts();
      if (renderings.has(active)) assert.deepEqual(readings, renderings.get(active));
      else renderings.set(active, readings);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    }
    await main.locator("button[data-state=error]").click();
    assert.equal(await page.evaluate(() => document.activeElement.id), "capacity");
    failed = true;
    await refresh();
    await main.getByText("无法刷新").waitFor();
    assert.match(await main.innerText(), /Codex · 已过期/);
    assert.equal(await main.locator("progress").count(), 0);
    assert.doesNotMatch(await main.innerText(), /已检测到|未找到|KiB|正常|16 \/ 16/);
    failed = false;
    sample.terminals = { limit: 16 };
    sample.system = {};
    await refresh();
    await main.getByText("Codex · 未知", { exact: true }).last().waitFor();
    await main.getByText("无法刷新").waitFor({state:"hidden"});
    assert.match(await main.locator("#capacity").innerText(), /未知/);
    assert.doesNotMatch(await main.innerText(), /已检测到|未找到|undefined|0 \/ 16|NaN/);
    await page.close();
  }
  assert.equal(state.writes.length, 0);
  console.log("三平台模拟通过，资源与容量并列，CLI 缺失、0/2/16 个终端、告警、失败与恢复");
}, (path, req, res, state) => {
  if (path === "/api/jmux/capabilities") return {
    platform: platform === "wsl" ? "linux" : platform,
    protocolVersion: 2, bootId: "test", assetRevision: state.revision,
    capabilities: { contractVersion: 1, quota: true },
  };
  if (path !== "/api/jmux/status") return;
  if (failed) { res.writeHead(503); res.end(); return false; }
  return sample;
});
