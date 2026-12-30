import assert from "node:assert/strict";
import { run } from "./server.mjs";

const remote = "/api/jmux/codex-remote";
let wsl, wslOnline = false;
let directories = 0,
  summaries = 0,
  pending;
const host = {
  id: "dev",
  hostKey: "host",
  host: "dev-linux",
  label: "dev",
  account: true,
  available: true,
};
const result = (name) => ({
  projects: [
    {
      id: "dev",
      hasMore: false,
      threads: [
        {
          id: name,
          title: name,
          cwd: "/work/demo",
          status: "idle",
          updatedAt: 123,
        },
      ],
    },
  ],
});

await run(
  async ({ browser, base }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      hasTouch: true,
      isMobile: true,
      viewport: { width: 390, height: 780 },
    });
    page.setDefaultTimeout(7000);
    const visible = (hidden) =>
      page.evaluate((value) => {
        Object.defineProperty(document, "hidden", {
          configurable: true,
          value,
        });
        document.dispatchEvent(new Event("visibilitychange"));
      }, hidden);
    const waitSummary = () =>
      page.waitForRequest("**/codex-remote/summary/dev");
    const title = (name) => page.locator(".remote-project strong").filter({ hasText: name });
    const start = waitSummary();
    await page.goto(base + "/#/codex");
    await start;
    await visible(true);
    await visible(false);
    // 首次解锁目录请求失败，即使没有网络事件，也要再次发现远程主机。
    await page.locator(".remote-project .project-toggle").click();
    await title("recovered").waitFor();
    assert.equal(directories, 3);
    pending();
    const refresh = page.getByRole("button", { name: "刷新", exact: true });
    const hung = waitSummary();
    await refresh.tap();
    await hung;
    await refresh.tap();
    await title("manual").waitFor();
    pending();
    await page.evaluate(() => window.dispatchEvent(new Event("online")));
    await title("online").waitFor();
    assert.equal(await title("stale").count(), 0);
    assert.equal(summaries, 5);
    // 仍有其他主机时，WSL 先出现，代理稍晚才启动。无需手动刷新。
    await page.clock.install();
    wsl = {...host,id:"wsl",host:"WSL · Ubuntu",hostKey:"wsl",archiveRead:true};
    await page.evaluate(() => window.dispatchEvent(new Event("online")));
    await page.getByText(/远程内容加载失败/).waitFor();
    await page.getByRole("button",{name:"已归档",exact:true}).click();
    await page.getByText(/远程内容加载失败/).waitFor();
    wslOnline = true;
    await page.clock.fastForward(4100);
    await page.getByText("WSL · Ubuntu",{exact:true}).waitFor();
    await page.getByText(/远程内容加载失败/).waitFor({state:"hidden"});
    wsl = undefined;
    await page.clock.fastForward(6100);
    await page.getByText("WSL · Ubuntu",{exact:true}).waitFor({state:"hidden"});
    wsl = {...host,id:"wsl",host:"WSL · Ubuntu",hostKey:"wsl",archiveRead:true};
    await page.clock.fastForward(6100);
    await page.getByText("WSL · Ubuntu",{exact:true}).waitFor();
    console.log(
      "锁屏中断、解锁目录失败重试、手动刷新、网络恢复和过期响应隔离通过",
    );
  },
  (path, req, res, state) => {
    if (path.endsWith("/capabilities"))
      return {
        bootId: "fixture",
        platform: "windows",
        protocolVersion: 2,
        assetRevision: state.revision,
        capabilities: {
          contractVersion: 1,
          taskRead: true,
          remoteCodex: true,
          codexControl: true,
        },
      };
    if (path.startsWith("/api/jmux/codex-tasks")) return { tasks: [] };
    if (path === remote) {
      if (++directories === 2) {
        res.writeHead(503);
        res.end();
        return false;
      }
      return { workspaces: wsl ? [host,wsl] : [host] };
    }
    if (path === remote + "/summary/wsl") {
      if (!wslOnline) { res.writeHead(503).end(); return false; }
      const data = result("wsl-recovered");
      data.archived = req.url.includes("archived=true");
      data.projects[0].id = "wsl";
      return data;
    }
    if (path === remote + "/summary/dev") {
      summaries++;
      if (summaries === 1 || summaries === 3) {
        pending = () => res.end(JSON.stringify(result("stale")));
        return false;
      }
      return result(
        summaries === 2 ? "recovered" : summaries === 4 ? "manual" : "online",
      );
    }
  },
);
