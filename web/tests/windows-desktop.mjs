import assert from "node:assert/strict";
import { chromium } from "playwright";
import { readFile, readdir, mkdir } from "node:fs/promises";
const root = new URL("../desktop-dist/", import.meta.url);
const resources = await readdir(new URL("assets/", root));
for (const file of resources) {
  const text = await readFile(new URL("assets/" + file, root), "utf8");
  assert(!/Xiaomi 15|jmux\.example\.com|示意码|Alex-PC|仅供预览/.test(text));
}
const phone = await readFile(
  new URL("../dist/bundle.json", import.meta.url),
  "utf8",
);
assert(!phone.includes("desktop-dist"));
const browser = await chromium.launch();
try {
  const page = await browser.newPage({
    viewport: { width: 1090, height: 758 },
    locale: "zh-CN",
    reducedMotion: "reduce",
  });
  const errors = [];
  page.setDefaultTimeout(4500);
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route("**/*", async (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== "http://jmux.local") {
      errors.push("unexpected origin");
      return route.abort();
    }
    const path = url.pathname.slice(1) || "index.html";
    assert(
      path === "index.html" ||
        resources.map((n) => "assets/" + n).includes(path),
    );
    return route.fulfill({
      path: decodeURIComponent(new URL(path, root).pathname),
    });
  });
  await page.addInitScript(() => {
    const data = {
      ready: true,
      computer: "Alex-PC",
      version: "1.0.0",
      origin: "https://jmux.example.com",
      rp: "jmux.example.com",
      port: 3001,
      bind: "127.0.0.1",
      paused: false,
      devices: [
        { name: "Xiaomi 15", id: "a", added: "2026-12-20" },
        { name: "iPad Air", id: "b", added: "2026-12-26" },
      ],
      sessions: [
        { title: "JMux", provider: "codex", cwd: "D:\\Projects\\JMux" },
        { title: "Studio", provider: "claude", cwd: "C:\\Studio" },
      ],
      flags: [false, false, false, false, false, false],
      startup: false,
      tools: "Codex",
      overrides: ["TRUSTED_PROXY_HOPS"],
      dataDir: "test",
      env: {
        HOST: "127.0.0.1",
        SERVER_PORT: "3001",
        CLIENT_IP_HEADER: "none",
        TRUSTED_PROXY_HOPS: "1",
        JMUX_WORKSPACE_HOME: "D:\\Projects",
        JMUX_DATA_DIR: "C:\\test",
        DATABASE_PATH: "C:\\test\\jmux.db",
        JMUX_ENV_FILE: "C:\\test\\jmux.env",
      },
      tunnel: {
        enabled: false,
        path: "",
        server: "",
        port: "7000",
        subdomain: "",
        status: "已有 HTTPS 代理",
      },
    };
    window.calls = [];
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async (value) => { window.copied = value; } },
    });
    if (location.search === "?setup") {
      data.ready = false;
      data.env.JMUX_WORKSPACE_HOME = "";
      data.origin = data.rp = "";
    }
    window.terminals = ["codex · WinCheck · 1234", "claude · 工作区 · 5678"];
    window.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      invoke: async (name, { request: r, reviewed }) => {
        if (name !== "desktop") throw Error(name);
        window.calls.push(r);
        switch (r.op) {
          case "status":
            return structuredClone(data);
          case "watchExit":
            window.trayExit = r.channel.onmessage;
            return;
          case "exitList":
            return [...window.terminals];
          case "exit":
            if (JSON.stringify(reviewed) !== JSON.stringify(window.terminals))
              throw "终端清单已变化，请取消后重新核对。";
            await new Promise((resolve) => setTimeout(resolve, 200));
            return;
          case "check":
            return;
          case "projects":
            return {
              remote: [{ id: "a".repeat(64), host: "Workstation", path: "/repo", level: 1, available: true }],
            };
          case "firewall":
            if (reviewed) throw "重试授权不应重启";
            return "已更新规则";
          case "origin":
            if (data.ready && !reviewed) throw "未核对重启终端";
            data.origin = r.origin;
            data.rp = r.rp;
            data.env.JMUX_WORKSPACE_HOME = r.workspace;
            data.ready = true;
            return;
          case "env":
            if (!reviewed || reviewed.length !== 2) throw "未核对重启终端";
            Object.assign(data.env, r.values);
            data.bind = data.env.HOST;
            return;
          case "permission":
            if (reviewed) throw "更改权限不应重启";
            data.flags[r.index] = r.value;
            return;
          case "pause":
            data.paused = r.paused;
            return;
          case "pair":
            throw "检查失败，未生成配对码。";
          case "revoke":
            data.devices = data.devices.filter((d) => d.id !== r.id);
            return;
        }
      },
    };
  });
  const btn = (name) => page.getByRole("button", { name, exact: true });
  const click = (name) => btn(name).click();
  const see = (name) =>
    page.getByText(name, { exact: false }).first().waitFor();
  const snap = async (title) => {
    if (!process.env.JMUX_DESKTOP_CAPTURES) return;
    await mkdir(process.env.JMUX_DESKTOP_CAPTURES, { recursive: true });
    await page.mouse.move(0, 0);
    await page.screenshot({
      path: process.env.JMUX_DESKTOP_CAPTURES + "/" + title + ".png",
    });
  };
  await page.goto("http://jmux.local/?setup");
  await page.getByLabel("手机访问地址").fill("https://test.example.org");
  await click("保存并启动");
  assert.equal(await page.evaluate(() => window.calls.some((r) => r.op === "origin")), false);
  await page.getByLabel("主工作区").fill("D:\\Projects");
  await click("保存并启动");
  await page.getByRole("button", { name: "概览" }).waitFor();
  assert.deepEqual(await page.evaluate(() => window.calls.find((r) => r.op === "origin")), {
    op: "origin", origin: "https://test.example.org", rp: "test.example.org",
    port: 3001, workspace: "D:\\Projects",
  });
  await page.goto("http://jmux.local/");
  await see("本机服务运行中");
  await snap("overview");
  await click("切换主题");
  await snap("dark");
  await click("切换主题");
  await click("暂停访问");
  await page.keyboard.press("Escape");
  assert(
    !(await page.evaluate(() => window.calls.some((r) => r.op === "pause"))),
  );
  await click("暂停访问");
  await click("确认");
  await see("手机访问已暂停");
  await click("恢复访问");
  await click("确认");
  await see("本机服务运行中");
  await click("配对设备");
  await see("检查失败");
  await snap("failed-pair");
  await click("取消配对");
  await click("工作区");
  await see("Workstation · /repo");
  await click("复制标识");
  await see("已复制远程项目标识");
  assert.equal(await page.evaluate(() => window.copied), "a".repeat(64));
  await snap("workspace");
  await click("设备管理");
  await page.getByText("Xiaomi 15").click();
  await click("撤销此设备");
  await click("确认");
  await page.getByText("Xiaomi 15").waitFor({ state: "detached" });
  await click("权限设置");
  const flags = ["终端控制", "任务写入", "审批与提问", "文件上传", "全局只读", "自动打开共享桌面"];
  for (const [index, name] of flags.entries()) {
    if (index === 5) await click("偏好设置");
    await page.getByRole("switch", { name, checked: false }).click();
    await click("确认");
    await page.getByRole("switch", { name, checked: true }).waitFor();
    assert.deepEqual(
      await page.evaluate(() => window.calls.filter((r) => r.op === "permission").at(-1)),
      { op: "permission", index, value: true },
    );
  }
  assert.equal(await page.evaluate(() => window.calls.some((r) => r.op === "exitList")), false);
  await click("环境变量");
  await click("重试授权");
  await see("已更新规则");
  await click("编辑");
  assert.equal(await page.getByLabel("主工作区（本机固定磁盘）").inputValue(), "D:\\Projects");
  await click("关闭弹窗");
  assert.equal(await page.getByLabel("代理跳数").isEditable(), false);
  assert.equal(await btn("保存环境变量并重启").isDisabled(), true);
  await page.getByLabel("监听地址 HOST").fill("0.0.0.0");
  await page.getByLabel("受信代理").fill("192.168.28.1");
  await page.getByLabel("客户端 IP 头").selectOption("x-real-ip");
  await snap("environment");
  await click("保存环境变量并重启");
  await see("将结束 2 个专用终端");
  await click("确认并重启");
  await see("0.0.0.0:3001");
  assert.deepEqual(
    await page.evaluate(() => window.calls.filter((r) => r.op === "env")),
    [{ op: "env", values: { HOST: "0.0.0.0", TRUSTED_PROXIES: "192.168.28.1", CLIENT_IP_HEADER: "x-real-ip" } }],
  );
  await click("待检查");
  await see("已通过");
  await click("概览");
  await see("手机访问正常");
  await click("偏好设置");
  await click("退出 JMux");
  await see("codex · WinCheck · 1234");
  await see("claude · 工作区 · 5678");
  await snap("exit-review");
  await page.keyboard.press("Escape");
  assert.equal(
    await page.evaluate(
      () => window.calls.filter((r) => r.op === "exit").length,
    ),
    0,
  );
  await page.evaluate(() => {
    window.trayExit();
  });
  await see("将结束 2 个专用终端");
  await page.evaluate(() => {
    window.trayExit();
    window.terminals.pop();
  });
  await click("确认退出");
  await see("终端清单已变化");
  assert.equal(await page.getByRole("dialog").count(), 1);
  await click("取消");
  await click("退出 JMux");
  await see("将结束 1 个专用终端");
  await btn("确认退出").evaluate((button) => {
    button.click();
    button.click();
  });
  await page.getByRole("dialog").waitFor({ state: "detached" });
  assert.equal(
    await page.evaluate(
      () => window.calls.filter((r) => r.op === "exit").length,
    ),
    2,
  );
  for (const [width, height] of [
    [1090, 758],
    [900, 640],
    [700, 550],
  ]) {
    await page.setViewportSize({ width, height });
    for (const name of [
      "概览",
      "工作区",
      "设备管理",
      "环境变量",
      "权限设置",
      "偏好设置",
    ]) {
      await click(name);
      assert.deepEqual(
        await page.evaluate(() =>
          [
            ...document.querySelectorAll(
              "main,aside,.hero,.drive,.session,.deviceRow",
            ),
          ]
            .filter((e) => e.scrollWidth > e.clientWidth + 2)
            .map((e) => e.className),
        ),
        [],
        name + width,
      );
    }
  }
  await page.setViewportSize({ width: 660, height: 480 });
  await page.evaluate(() => {
    window.terminals = Array.from(
      { length: 16 },
      (_, i) =>
        "codex · " + "项目".repeat(32) + " · " + String(i).padStart(36, "0"),
    );
  });
  await page.getByRole("switch", { name: "关闭时收起到托盘" }).click();
  await click("关闭");
  await see("将结束 16 个专用终端");
  const list = page.locator("dialog ul");
  assert.equal(await list.locator("li").count(), 16);
  assert(
    await list.evaluate(
      (el) =>
        el.scrollHeight > el.clientHeight && el.scrollWidth === el.clientWidth,
    ),
  );
  await list.locator("li").last().scrollIntoViewIfNeeded();
  assert(
    await btn("确认退出").evaluate(
      (el) => el.getBoundingClientRect().bottom <= innerHeight,
    ),
  );
  await snap("exit-long");
  await click("取消");
  await page.getByRole("dialog").waitFor({ state: "detached" });
  assert.deepEqual(errors, []);
  console.log("首次配置、六页交互、权限即时切换、远程项目、环境变量、退出确认及窗口尺寸通过");
} finally {
  await browser.close();
}
