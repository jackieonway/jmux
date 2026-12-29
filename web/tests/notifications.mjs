import assert from "node:assert/strict";
import { run } from "./server.mjs";
await run(
  async ({ browser, base }) => {
    const p = await browser.newPage({ locale: "zh-CN" });
    p.setDefaultTimeout(5000);
    await p.addInitScript(() => {
      window.sentNotice = [];
      class FakeNotification {
        static permission = "default";
        static async requestPermission() {
          this.permission = "granted";
          return "granted";
        }
      }
      Object.defineProperty(window, "Notification", {
        value: FakeNotification,
      });
      Object.defineProperty(navigator.serviceWorker, "ready", {
        value: Promise.resolve({
          showNotification: async (title, options) =>
            window.sentNotice.push({ title, options }),
        }),
      });
    });
    await p.goto(base + "/#/settings");
    await p.getByRole("button", { name: "启用并测试本机通知" }).click();
    await p.getByText("测试通知已发出").waitFor();
    assert.equal(await p.evaluate(() => window.sentNotice.length), 1);
    assert.match(await p.locator("main").innerText(), /后台推送尚不可用/);
    await p.evaluate(() => {
      Notification.permission = "denied";
      localStorage.removeItem("jmux.ui.local-notifications");
      window.sentNotice.length = 0;
    });
    await p.getByRole("button", { name: "停用本机通知" }).click();
    await p.getByRole("button", { name: "启用并测试本机通知" }).click();
    await p.getByText("请在系统和浏览器设置中允许 JMux 通知。").waitFor();
    assert.equal(await p.evaluate(() => window.sentNotice.length), 0);
    console.log("用户授权、拒绝、本机测试通知及后台推送状态提示通过");
  },
  (path, req, res, state) => {
    if (path.endsWith("capabilities"))
      return {
        bootId: "demo",
        assetRevision: state.revision,
        protocolVersion: 2,
        capabilities: { preferences: true },
      };
    if (path.endsWith("/devices"))
      return { devices: [{ id: "self", deviceName: "test", lastUsedAt: 0 }] };
    if (path.endsWith("/user")) return { credentialId: "self" };
    if (path.endsWith("notification-preferences"))
      return {
        preferences: { events: { stop: false } },
        delivery: { enabled: false },
      };
    if (path.endsWith("claude-quota")) return { claude: { capture: "off" } };
  },
);

await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      hasTouch: true,
      viewport: { width: 375, height: 740 },
    });
    p.setDefaultTimeout(7000);
    await p.context().grantPermissions(["notifications"], { origin: base });
    const devtools = await p.context().newCDPSession(p);
    let registrationId;
    devtools.on(
      "ServiceWorker.workerRegistrationUpdated",
      ({ registrations }) => {
        const current = registrations.find(
          (item) => item.scopeURL === base + "/",
        );
        if (current) registrationId = current.registrationId;
      },
    );
    await devtools.send("ServiceWorker.enable");
    await p.addInitScript(() => {
      let active = null;
      Object.defineProperty(PushManager.prototype, "getSubscription", {
        value: async () => active,
      });
      Object.defineProperty(PushManager.prototype, "subscribe", {
        value: async (options) => {
          if (
            !options.userVisibleOnly ||
            options.applicationServerKey.length !== 65
          )
            throw Error();
          const endpoint = "https://web.push.apple.com/fixture";
          active = {
            endpoint,
            toJSON: () => ({
              endpoint,
              keys: { auth: "test", p256dh: "test" },
            }),
            unsubscribe: async () => {
              active = null;
              return true;
            },
          };
          return active;
        },
      });
    });
    await p.goto(base + "/#/settings");
    const btn = (name) => p.getByRole("button", { name, exact: true });
    await btn("启用并测试本机通知").tap();
    await p.getByText(/推送服务已接收/).waitFor();
    assert.equal(
      await btn("启用采集").evaluate(
        (e) =>
          e.getBoundingClientRect().height >= 44 &&
          getComputedStyle(e).backgroundColor !== "rgba(0, 0, 0, 0)",
      ),
      true,
    );
    assert(registrationId);
    await devtools.send("ServiceWorker.deliverPushMessage", {
      origin: base,
      registrationId,
      data: JSON.stringify({ kind: "codex-task", id: "task-1" }),
    });
    await p.waitForFunction(async () =>
      (await (await navigator.serviceWorker.ready).getNotifications()).some(
        (n) =>
          n.data.path === "/#/codex-task/task-1" && n.body.includes("Codex"),
      ),
    );
    const worker = p.context().serviceWorkers()[0];
    const clickTarget = async tag => worker.evaluate(async tag => {
      const [notification] = await self.registration.getNotifications({tag});
      const original = self.clients.openWindow;
      let resolve;
      const destination = new Promise(done => { resolve = done; });
      self.clients.openWindow = async url => { resolve(url); return null; };
      try {
        self.dispatchEvent(new NotificationEvent("notificationclick", {notification}));
        return await Promise.race([destination, new Promise(done => setTimeout(() => done(null), 3000))]);
      } finally {
        self.clients.openWindow = original;
      }
    }, tag);
    assert.equal(await clickTarget("jmux-codex-task-task-1"), base+"/#/codex-task/task-1");
    await devtools.send("ServiceWorker.deliverPushMessage", {
      origin: base, registrationId,
      data: JSON.stringify({kind:"dedicated",id:"cli-2",body:"private"}),
    });
    await p.waitForFunction(async () =>
      (await (await navigator.serviceWorker.ready).getNotifications()).some(
        n => n.data.path === "/#/dedicated/cli-2" && n.body.includes("Claude") && !n.body.includes("private"),
      ));
    assert.equal(await clickTarget("jmux-dedicated-cli-2"), base+"/#/dedicated/cli-2");
    const pause = p.getByRole("checkbox", {name:"会话完成通知"});
    // 偏好写入得到服务端确认后，受控复选框才会切换状态。
    assert(await pause.isChecked());
    await pause.tap();
    await p.getByRole("checkbox", {name:"会话完成通知", checked:false}).waitFor();
    await p.getByText(/会话完成通知已暂停|完成通知已暂停/).waitFor();
    await pause.tap();
    await p.getByRole("checkbox", {name:"会话完成通知", checked:true}).waitFor();
    await btn("停用本机通知").tap();
    await p.getByText("已停用本机通知").waitFor();
    assert.deepEqual(
      state.writes.map((path) => path.split("/").at(-1)),
      ["subscribe", "test", "notification-preferences","notification-preferences","unsubscribe"],
    );
    console.log(
      "Windows 设备订阅、暂停、两类模拟推送、Service Worker 展示与点击目标、取消订阅通过",
    );
  },
  (path, req, res, state) => {
    if (path.endsWith("capabilities"))
      return {
        bootId: "demo",
        assetRevision: state.revision,
        protocolVersion: 2,
        platform:"windows",
        capabilities: {contractVersion:1, preferences: true,notifications:true,quota:true },
      };
    if (path.endsWith("/devices"))
      return { devices: [{ id: "self", deviceName: "test", lastUsedAt: 0 }] };
    if (path.endsWith("/user")) return { credentialId: "self" };
    if (path.endsWith("notification-preferences") && req.method === "PUT") {
      let raw="";
      req.on("data", chunk=> raw+=chunk);
      req.on("end", ()=>res.end(JSON.stringify({preferences:{events:JSON.parse(raw).events},delivery:{enabled:true,registered:true}})));
      return false;
    }
    if (path.endsWith("notification-preferences"))
      return {
        preferences: { events: { stop: true } },
        delivery: { enabled: true },
      };
    if (path.endsWith("claude-quota")) return { claude: { capture: "off" } };
    if (path.endsWith("vapid-public-key"))
      return { publicKey: Buffer.alloc(65, 3).toString("base64url") };
    if (path.endsWith("/subscribe")) return { device: { registered: true } };
    if (path.endsWith("/test")) return { sent: 1 };
    if (path.endsWith("/unsubscribe")) return { device: { registered: false } };
  },
);
