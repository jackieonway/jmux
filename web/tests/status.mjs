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
        { id: "secondary", usedPercent: 20, resetsAt: now + 10000 },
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
    await p.clock.install({ time: now });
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
      /1小时/,
      /13:00:00/,
      /102.0%/,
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
    await main.locator("button[data-state=error]").click();
    assert.equal(await p.evaluate(() => document.activeElement.id), "codex0");
    await p.clock.fastForward(11000);
    assert.match(await p.locator("#codex1").innerText(), /过期/);
    await p.clock.fastForward(52000);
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
    assert.doesNotMatch(await text(), /%|KiB|倒计时|正常/);
    assert.equal(state.writes.length, 0);
    assert(!state.requests.some((r) => r.includes("claude-quota")));
    console.log(
      "固定 UTC：单位、百分比、最高告警定位、重置与过期、缺值和零授权写入通过",
    );
  },
  (path) => (path === "/api/jmux/status" ? sample : undefined),
);
