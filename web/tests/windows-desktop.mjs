import assert from "node:assert/strict";
import { chromium } from "playwright";
import { readFile, readdir, mkdir } from "node:fs/promises";
const root = new URL("../desktop-dist/", import.meta.url);
const resources = await readdir(new URL("assets/", root));
for (const file of resources) {
  const text = await readFile(new URL("assets/" + file, root), "utf8");
  assert(!/Xiaomi 15|jmux\.example\.com|示意码|Alex-PC|仅供预览/.test(text));
  assert(!/JMUX_WORKSPACE_|JMUX_CODEX_REMOTE_|主工作区|复制标识|项目授权/.test(text));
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
      flags: [false, false, false, false, false, false, false],
      startup: false,
      tools: "Codex",
      codexExe: "C:\\Programs\\Codex\\bin\\codex.exe",
      overrides: ["TRUSTED_PROXY_HOPS"],
      dataDir: "test",
      env: {
        HOST: "127.0.0.1",
        SERVER_PORT: "3001",
        CLIENT_IP_HEADER: "none",
        TRUSTED_PROXY_HOPS: "1",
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
    let ticket = 0;
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async (value) => { window.copied = value; } },
    });
    if (location.search === "?setup") {
      data.ready = false;
      data.origin = data.rp = "";
    }
    window.terminals = ["codex · WinCheck · 1234", "claude · Studio · 5678"];
    window.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      invoke: async (name, { request: r, reviewed }) => {
        if (name !== "desktop") throw Error(name);
        window.calls.push(r);
        switch (r.op) {
          case "status":
            return structuredClone(data);
          case "pickCliFolder":
            return window.selectedFolder ?? null;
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
            if (window.proxyError) throw window.proxyError;
            return;
          case "openDesktop":
            return;
          case "firewall":
            if (reviewed) throw "重试授权不应重启";
            return "已更新规则";
          case "origin":
            if (data.ready && !reviewed) throw "未核对重启终端";
            data.origin = r.origin;
            data.rp = r.rp;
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
            if (window.proxyError) throw window.proxyError;
            ticket++;
            return {
              code: "fixture-" + ticket,
              image: "data:image/svg+xml," + encodeURIComponent(
                '<svg xmlns="http://www.w3.org/2000/svg"><title>fixture-' + ticket + '</title></svg>',
              ),
              expires: Date.now() + 60000,
            };
          case "ticket":
            return "waiting";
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
  assert.equal(await page.locator("form input").count(), 3);
  await click("保存并启动");
  await page.getByRole("button", { name: "概览" }).waitFor();
  assert.deepEqual(await page.evaluate(() => window.calls.find((r) => r.op === "origin")), {
    op: "origin", origin: "https://test.example.org", rp: "test.example.org",
    port: 3001,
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
  const proxyError = "公网 /health 返回 502，请检查 frpc 目标地址、端口和防火墙。";
  const setProxyError = (reason) => page.evaluate((message) => {
    window.proxyError = message;
  }, reason);
  const pair = page.getByRole("dialog", { name: "配对设备" });
  const qr = pair.getByAltText("手机配对二维码");
  const failedPair = async () => {
    await pair.getByText(proxyError, { exact: true }).waitFor();
    assert.equal(await qr.count(), 0);
    assert.doesNotMatch(await pair.innerText(), /手动配对码|fixture-|剩余/);
  };
  await setProxyError(proxyError);
  await click("配对设备");
  await failedPair();
  await snap("failed-pair");
  await setProxyError("");
  await click("刷新配对码");
  await pair.getByText("fixture-1", { exact: true }).waitFor();
  await qr.waitFor();
  const firstImage = await qr.getAttribute("src");
  await setProxyError(proxyError);
  await click("刷新配对码");
  await failedPair();
  await setProxyError("");
  await click("刷新配对码");
  await pair.getByText("fixture-2", { exact: true }).waitFor();
  await qr.waitFor();
  assert.notEqual(await qr.getAttribute("src"), firstImage);
  assert.equal(await pair.getByText(proxyError, { exact: true }).count(), 0);
  await click("取消配对");
  await click("查看会话");
  await see("专用终端");
  await see("127.0.0.1:3001");
  await snap("sessions");
  await page.locator(".session").filter({ hasText: "Studio" }).click();
  await see("会话详情");
  assert.equal(await page.getByRole("dialog").getByText("C:\\Studio").count(), 1);
  await click("关闭弹窗");
  await click("打开共享桌面");
  assert.equal(await page.evaluate(() => window.calls.filter((r) => r.op === "openDesktop").length), 1);
  assert.equal(await page.evaluate(() => window.calls.some((r) => r.op === "projects")), false);
  await click("设备管理");
  await page.getByText("Xiaomi 15").click();
  await click("撤销此设备");
  await click("确认");
  await page.getByText("Xiaomi 15").waitFor({ state: "detached" });
  await click("权限设置");
  const flags = ["终端控制", "任务写入", "审批与提问", "文件上传", "全局只读", "自动打开共享桌面", "退出时关闭 ChatGPT"];
  for (const [index, name] of flags.entries()) {
    if (index === 5) await click("偏好设置");
    if (index === 6) await snap("desktop-preferences");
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
  assert.equal(await page.getByRole("dialog").locator("input").count(), 3);
  assert.equal(await page.getByLabel("手机访问地址").inputValue(), "https://jmux.example.com");
  await click("关闭弹窗");
  assert.equal(await page.getByLabel("代理跳数").isEditable(), false);
  await see("当前 Codex：C:\\Programs\\Codex\\bin\\codex.exe");
  assert.equal(await page.getByLabel("CLI 搜索路径").inputValue(), "");
  await click("选择文件夹");
  assert.equal(await btn("保存环境变量并重启").isDisabled(), true);
  const cli = page.getByLabel("CLI 搜索路径");
  await cli.fill("C:\\Tools");
  await page.evaluate(() => { window.selectedFolder = "D:\\命令行 工具"; });
  await click("选择文件夹");
  await click("选择文件夹");
  assert.equal(await cli.inputValue(), "D:\\命令行 工具;C:\\Tools");
  await page.evaluate(() => { window.selectedFolder = null; });
  await click("选择文件夹");
  assert.equal(await cli.inputValue(), "D:\\命令行 工具;C:\\Tools");
  assert.equal(await page.evaluate(() => window.calls.some((r) => r.op === "env")), false);
  await page.getByLabel("监听地址 HOST").fill("0.0.0.0");
  await page.getByLabel("受信代理").fill("192.168.28.1");
  await page.getByLabel("客户端 IP 头").selectOption("x-real-ip");
  await page.getByLabel("入口解析 IP").fill("192.0.2.10");
  await page.getByLabel("CLI 搜索路径").fill("C:\\Tools");
  await snap("environment");
  await click("保存环境变量并重启");
  await see("将结束 2 个专用终端");
  await click("确认并重启");
  await see("0.0.0.0:3001");
  assert.deepEqual(
    await page.evaluate(() => window.calls.filter((r) => r.op === "env")),
    [{ op: "env", values: { HOST: "0.0.0.0", TRUSTED_PROXIES: "192.168.28.1", CLIENT_IP_HEADER: "x-real-ip", JMUX_ORIGIN_IP: "192.0.2.10", JMUX_CLI_PATH: "C:\\Tools" } }],
  );
  await setProxyError(proxyError);
  await click("待检查");
  await btn("检查失败").waitFor();
  assert.equal(await page.getByRole("alert").textContent(), proxyError);
  await setProxyError("");
  await click("检查失败");
  await see("已通过");
  assert.equal(await page.getByRole("alert").count(), 0);
  await click("概览");
  await see("手机访问正常");
  await click("偏好设置");
  await click("退出 JMux");
  await page.getByRole("dialog").getByText(/请求退出由 JMux 打开的 Codex 共享桌面/).waitFor();
  await see("codex · WinCheck · 1234");
  await see("claude · Studio · 5678");
  await snap("exit-review");
  await page.keyboard.press("Escape");
  assert.equal(
    await page.evaluate(
      () => window.calls.filter((r) => r.op === "exit").length,
    ),
    0,
  );
  await page.getByRole("switch", { name: "退出时关闭 ChatGPT", checked: true }).click();
  await click("确认");
  await page.getByRole("switch", { name: "退出时关闭 ChatGPT", checked: false }).waitFor();
  await page.getByRole("switch", { name: "自动打开共享桌面", checked: true }).waitFor();
  await page.evaluate(() => {
    window.trayExit();
  });
  await see("ChatGPT 将保持运行");
  assert.equal(await page.getByText(/请求退出由 JMux/).count(), 0);
  await snap("exit-keep-desktop");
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
      "会话",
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
              "main,aside,.hero,.session,.deviceRow",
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
  await click("概览");
  await click("复制地址");
  await see("已复制手机访问地址");
  assert.equal(await page.evaluate(() => window.copied), "https://jmux.example.com");
  assert.deepEqual(errors, []);
  console.log("首次配置、六页交互、权限即时切换、会话详情、共享桌面入口、环境变量、退出确认及窗口尺寸通过");
} finally {
  await browser.close();
}
