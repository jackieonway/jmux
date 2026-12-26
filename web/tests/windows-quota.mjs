import { run } from "./server.mjs";
import assert from "node:assert/strict";

const now = Date.UTC(2026, 11, 26, 9);
let preferences = true,
  capture = "off",
  source = "ok",
  reason,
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
    await page.setViewportSize({width:320,height:640});
    for (const [status, code, label] of [
      ["unsupported","provider_no_account","请在服务商后台查看额度"],
      ["unsupported","provider_account","请在服务商后台查看额度"],
      ["unauthorized","login_required","需要登录 Codex"],
      ["unauthorized","authentication_failed","额度查询认证失败"],
      ["unauthorized","access_denied","额度查询被拒绝"],
      ["untrusted","untrusted_endpoint","无法确认控制端点归属"],
      ["disabled","offline","控制服务离线"],
      ["unreadable","timeout","额度查询超时"],
      ["unsupported","unsupported","控制端不支持额度查询"],
      ["unsupported","no_windows","当前服务未提供额度窗口"],
      ["unreadable","source_error","无法读取额度"],
    ]) {
      source=status;
      reason=code;
      const response=page.waitForResponse(r=>r.url().endsWith("/api/jmux/status"));
      await btn("刷新").click();
      await response;
      await text("Codex · "+label).waitFor();
      if(code==="provider_no_account") await page.getByText(/当前服务无需 OpenAI 登录/).waitFor();
      if(code==="provider_account") await page.getByText(/当前认证方式无法通过 Codex/).waitFor();
      assert.equal(await page.locator("progress").count(),0);
      assert(await page.locator(".metrics").evaluate(el=>el.scrollWidth<=el.clientWidth));
    }
    assert.equal(state.writes.length,0);
    const en=await browser.newPage({locale:"en-US",viewport:{width:320,height:640}});
    reason="provider_no_account";
    source="unsupported";
    await en.goto(base+"/#/status");
    await en.getByText(/Check your provider’s usage dashboard/).waitFor({timeout:5000});
    assert.equal(await en.locator("progress").count(),0);
    assert(await en.locator(".metrics").evaluate(el=>el.scrollWidth<=el.clientWidth));
    await en.close();
    reason=undefined;
    await page.setViewportSize({width:390,height:844});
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
        quotas: { claude: quota(93), codex: {...quota(100),reason} },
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
