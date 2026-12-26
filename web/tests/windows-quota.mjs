import { run } from "./server.mjs";
import assert from "node:assert/strict";

const now = Date.UTC(2026, 11, 26, 9);
let preferences = true,
  capture = "off",
  source = "ok",
  conflict = false;
const edits = [];
await run(
  async ({ browser, base, state }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      timezoneId: "UTC",
      viewport: { width: 390, height: 844 },
    });
    page.setDefaultTimeout(5000);
    await page.clock.setFixedTime(now);
    const btn = (name) => page.getByRole("button", { name, exact: true });
    const text = (name) => page.getByText(name, { exact: true });
    const set = async (label) => {
      await btn(label).click();
      await btn("确认").evaluate((el) => {
        el.click();
        el.click();
      });
      await page.locator("dialog").waitFor({ state: "detached" });
    };
    await page.goto(base + "/#/status");
    await page.locator("#claude0").waitFor();
    assert.match(await page.locator("#claude0").innerText(), /临界/);
    assert.match(await page.locator("#codex0").innerText(), /已用尽/);
    for (const id of ["codex", "claude"]) {
      assert.match(await page.locator("#" + id + "0").innerText(), /10:00:00/);
      assert.match(await page.locator("#" + id + "1").innerText(), /过期/);
    }
    for (const [state, label] of [
      ["disabled", "未启用"],
      ["unauthorized", "未获授权"],
      ["unreadable", "来源异常"],
      ["unsupported", "未提供配额"],
    ]) {
      source = state;
      await btn("刷新").click();
      for (const provider of ["Claude", "Codex"])
        await text(provider + " · " + label).waitFor();
      assert.equal(await page.locator("progress").count(), 0);
    }
    await page.goto(base + "/#/settings");
    await btn("启用采集").click();
    await page.getByText(/已有自定义命令会保留/).waitFor();
    await btn("取消").click();
    await page.locator("dialog").waitFor({ state: "detached" });
    assert.equal(edits.length, 0);
    await set("启用采集");
    await set("停用采集");
    await btn("启用采集").waitFor();
    capture = "moved";
    await page.reload();
    await set("修复采集路径");
    await btn("停用采集").waitFor();
    assert.deepEqual(
      edits.map((e) => e.enabled),
      [true, false, true],
    );
    preferences = false;
    await page.reload();
    await btn("停用采集").waitFor();
    assert(await btn("停用采集").isDisabled());
    preferences = true;
    capture = "off";
    conflict = true;
    await page.reload();
    await set("启用采集");
    await page.getByText(/已有自定义状态栏/).waitFor();
    assert.equal(await btn("启用采集").count(), 0);
    assert.equal(edits.length, 4);
    assert.equal(new Set(edits.map((e) => e.operationId)).size, 4);
    assert(state.writes.every((s) => s === "/api/jmux/status/claude-quota"));
    assert(!state.requests.some((s) => s.includes("notification-preferences")));
    console.log(
      "Windows 配额与设置模拟通过，双提供方状态、撤销确认、权限、去重、修复及自定义状态栏保护",
    );
  },
  (path, req, res, state) => {
    if (path.endsWith("/capabilities"))
      return {
        platform: "windows",
        protocolVersion: 2,
        assetRevision: state.revision,
        bootId: "quota",
        capabilities: { contractVersion: 1, quota: true, preferences },
      };
    if (path === "/api/auth/user") return { credentialId: "fixture" };
    if (path === "/api/auth/devices") return { devices: [{ id: "fixture" }] };
    if (path === "/api/jmux/status") {
      const quota = (usedPercent) => ({
        state: source,
        capturedAt: now,
        windows: [
          { id: "current", resetsAt: now + 3600000, usedPercent },
          { id: "ended", resetsAt: now - 5000, usedPercent: 71 },
        ],
      });
      return {
        generatedAt: now,
        system: { environment: "Windows x64" },
        quotas: { claude: quota(93), codex: quota(100) },
      };
    }
    if (path.endsWith("/claude-quota")) {
      if (req.method === "GET") return { claude: { capture } };
      assert.equal(req.method, "PUT");
      assert.equal(req.headers["x-jmux-boot"], "quota");
      assert.equal(req.headers["x-jmux-assets"], state.revision);
      let raw = "";
      req.on("data", (data) => (raw += data));
      req.on("end", () => {
        const entry = JSON.parse(raw);
        edits.push(entry);
        if (conflict) {
          res.writeHead(409);
          res.end(JSON.stringify({ code: "CLAUDE_STATUSLINE_CHANGED" }));
          return;
        }
        capture = entry.enabled ? "on" : "off";
        res.end(JSON.stringify({ claude: { capture } }));
      });
      return false;
    }
  },
);
