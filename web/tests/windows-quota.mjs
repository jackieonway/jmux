import { run } from "./server.mjs";
import assert from "node:assert/strict";

const now = Date.UTC(2026, 11, 26, 9);
let preferences = true,
  capture = "off",
  source = "ok",
  codexSample,
  wsl,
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
    assert.match(await page.locator("#codex0").innerText(), /剩余 0\.0%/);
    assert.equal(await page.locator("#codex0 h2").innerText(), "Codex · 5小时");
    await page.getByText(/Codex · 实时查询 · .*09:00:00/).waitFor();
    for (const id of ["codex", "claude"]) {
      assert.match(await page.locator("#" + id + "0").innerText(), /10:00:00/);
      assert.match(await page.locator("#" + id + "1").innerText(), /等待新周期数据/);
      assert.doesNotMatch(await page.locator("#" + id + "1").innerText(), /%|距重置|已用尽/);
    }
    await page.setViewportSize({ width: 320, height: 640 });
    codexSample = {
      state: "ok", source: "rollout", capturedAt: now - 60000,
      windows: [
        { id: "primary", windowMinutes: 300, usedPercent: 23.5, resetsAt: now + 3600000 },
        { id: "secondary", windowMinutes: 10080, usedPercent: 57, resetsAt: now + 90000000 },
      ],
    };
    await btn("刷新").click();
    await page.getByText(/Codex · 本地记录 · .*08:59:00/).waitFor();
    assert.equal(await page.locator("#codex0 h2").innerText(), "Codex · 5小时");
    assert.equal(await page.locator("#codex1 h2").innerText(), "Codex · 7天");
    assert.match(await page.locator("#codex0").innerText(), /已用 23\.5%[\s\S]*剩余 76\.5%/);
    assert.match(await page.locator("#codex1").innerText(), /已用 57\.0%[\s\S]*剩余 43\.0%/);
    assert.match(await page.locator("#codex1").innerText(), /重置时间 · .*27.*10:00:00/);
    wsl = [{ ...codexSample, distribution: "Ubuntu-24.04-New", windows: [codexSample.windows[1]] }];
    await btn("刷新").click();
    await text("Codex · WSL · Ubuntu-24.04-New · 7天").waitFor();
    assert.match(await page.locator("#wsl-0-0").innerText(), /剩余 43\.0%/);
    assert.equal(await page.locator("#codex0 h2").innerText(), "Codex · Windows · 5小时");
    assert(await page.locator(".metrics").evaluate(el => el.scrollWidth <= el.clientWidth));
    wsl = undefined;
    codexSample = {
      state: "ok", source: "rollout", capturedAt: now - 901000, reason: "offline",
      windows: [
        { id: "primary", usedPercent: 100, resetsAt: now + 300000 },
        { id: "secondary", usedPercent: 99, expired: true, resetsAt: now + 600000 },
      ],
    };
    await btn("刷新").click();
    await page.getByText(/Codex · 本地记录 · .*08:44:59/).waitFor();
    assert.match(await page.locator("#codex0").innerText(), /等待更新[\s\S]*上次已用 100\.0%/);
    assert.match(await page.locator(".metrics").innerText(), /控制服务离线/);
    assert.doesNotMatch(await page.locator("#codex0").innerText(), /剩余|距重置|已用尽/);
    assert.equal(await page.locator("#codex0 progress").count(), 0);
    assert.doesNotMatch(await page.locator("#codex1").innerText(), /%|已用尽/);
    assert.match(await page.locator(".metrics button[data-state=error]").innerText(), /Claude/);
    delete codexSample.reason;
    codexSample.capturedAt = now;
    codexSample.windows[0] = { id: "primary", usedPercent: 38, exhausted: true };
    await btn("刷新").click();
    await page.getByText(/Codex · 本地记录 · .*09:00:00/).waitFor();
    const limited = await page.locator("#codex0").innerText();
    assert.match(limited, /已限流/);
    assert.match(limited, /已用 38\.0%/);
    assert.match(limited, /剩余 62\.0%/);
    assert.match(limited, /重置时间 · 未知/);
    assert.doesNotMatch(limited, /已用尽|距重置/);
    assert.equal(await page.locator("#codex0 h2").innerText(), "Codex · 主窗口");
    assert.match(await page.locator("#codex1").innerText(), /等待新周期数据/);
    assert(await page.locator(".metrics").evaluate(el => el.scrollWidth <= el.clientWidth));
    codexSample = undefined;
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
      const response=page.waitForResponse(r=>r.url().endsWith("/api/jmux/status?refreshQuota=1"));
      await btn("刷新").click();
      await response;
      await text("Codex · "+label).waitFor();
      if(code==="provider_no_account") await page.getByText(/当前服务无需 OpenAI 登录/).waitFor();
      if(code==="provider_account") await page.getByText(/当前认证方式无法通过 Codex/).waitFor();
      assert.equal(await page.locator("progress").count(),0);
      assert(await page.locator(".metrics").evaluate(el=>el.scrollWidth<=el.clientWidth));
    }
    assert.equal(state.writes.length,0);
    const en=await browser.newPage({locale:"en-US",timezoneId:"UTC",viewport:{width:320,height:640}});
    reason="provider_no_account";
    source="unsupported";
    await en.goto(base+"/#/status");
    await en.getByText(/Check your provider’s usage dashboard/).waitFor({timeout:5000});
    assert.equal(await en.locator("progress").count(),0);
    assert(await en.locator(".metrics").evaluate(el=>el.scrollWidth<=el.clientWidth));
    source = "ok";
    reason = undefined;
    codexSample = {
      state: "ok", source: "appServer", capturedAt: now,
      windows: [
        { id: "primary", windowMinutes: 300, usedPercent: 0, resetsAt: now + 3600000 },
        { id: "secondary", windowMinutes: 10080, usedPercent: 99.99, resetsAt: now + 86400000 },
      ],
    };
    await en.getByRole("button", { name: "Refresh", exact: true }).click();
    await en.getByText(/Codex · Live query/).waitFor({timeout:5000});
    assert.equal(await en.locator("#codex0 h2").innerText(), "Codex · 5h");
    assert.equal(await en.locator("#codex1 h2").innerText(), "Codex · 7d");
    const primary = await en.locator("#codex0").innerText();
    assert.match(primary, /Used 0\.0%/);
    assert.match(primary, /Remaining 100\.0%/);
    assert.match(primary, /Resets in /);
    assert.match(primary, /Reset time · .*10:00:00/);
    assert.match(await en.locator("#codex1").innerText(), /Remaining <0\.1%/);
    assert.doesNotMatch(await en.locator("#codex1").innerText(), /Exhausted/);
    assert(await en.locator(".metrics").evaluate(el=>el.scrollWidth<=el.clientWidth));
    await en.close();
    codexSample=undefined;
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
          { id: "current", windowMinutes: 300, resetsAt: now + 3600000, usedPercent },
          { id: "ended", resetsAt: now - 5000, usedPercent: 71 },
        ],
      });
      return {
        generatedAt: now,
        system: { environment: "Windows x64" },
        quotas: { wsl, claude: quota(93), codex: codexSample ?? {...quota(100),source:"appServer",reason} },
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
