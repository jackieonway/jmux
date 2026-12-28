const fs = require("node:fs"),
  assert = require("node:assert/strict");
module.exports = (home, until) => {
  fs.writeFileSync(
    home + "/claude",
    `#!/usr/bin/python3
import os,signal,sys,tty,select
assert sys.argv[1]=='--session-id' and len(sys.argv[2])==36
assert sys.argv[3:5]==['--permission-mode','plan'] or sys.argv[3:]==['--dangerously-skip-permissions','--effort','high']
open('args','w').write(repr(sys.argv[1:]))
signal.alarm(45)
open('pid','w').write(str(os.getpid()))
tty.setraw(0)
with open('received','ab',buffering=0) as log:
    last=None
    while not os.path.exists('stop'):
        size=os.get_terminal_size(0)
        if size!=last:
            open('size','w').write('%d:%d'%size)
            last=size
        if select.select([0],[],[],.05)[0]:
            data=os.read(0,16384)
            if not data:break
            log.write(data)
            os.write(1,data)
open('done','w').close()
`,
    { mode: 0o700 },
  );
  const get = (name) =>
    fs.existsSync(home + "/" + name)
      ? fs.readFileSync(home + "/" + name, "utf8")
      : null;
  const btn = (page, name) => page.getByRole("button", { name, exact: true });
  return async (page) => {
    try {
      let posts = 0;
      page.on("request", (r) => {
        if (r.method() === "POST" && r.url().endsWith("/dedicated")) posts++;
      });
      const sessions = () =>
        page.evaluate(
          async () =>
            (await (await fetch("/api/providers/dedicated")).json()).sessions,
        );
      await page.goto(new URL("/#/new", page.url()).href);
      await page.getByRole("button", { name: /Claude/ }).click();
      await page.getByLabel("名称").fill("test");
      const selectDir = async (path) => {
        await btn(page, "选择目录").click();
        await page.getByLabel("目录路径").fill(path);
        await btn(page, "使用此目录").click();
      };
      const removed = home + "/removed";
      fs.mkdirSync(removed);
      await selectDir(removed);
      fs.rmdirSync(removed);
      await btn(page, "创建专用会话").click();
      await page.keyboard.press("Escape");
      await page.locator("dialog").waitFor({ state: "hidden" });
      assert.equal(posts, 0);
      await btn(page, "创建专用会话").click();
      await btn(page, "确认创建").click();
      await page.getByText(/创建被拒绝/).waitFor();
      assert.equal(posts, 1);
      assert.equal((await sessions()).length, 0);
      await selectDir(home);
      await btn(page, "创建专用会话").click();
      await btn(page, "确认创建").evaluate((b) => {
        b.click();
        b.click();
      });
      await btn(page, "打开终端").click();
      await btn(page, "连接").waitFor();
      assert.equal(posts, 2);
      const rows = await sessions();
      assert.equal(rows.length, 1);
      const id = rows[0].id;
      assert(page.url().endsWith(id));
      assert.equal(await btn(page, "改名").count(), 0);
      await until(() => get("size") === "80:24");
      await btn(page, "连接").click();
      await btn(page, "Tab").waitFor();
      await until(() => !!get("size") && get("size") !== "80:24");
      const portrait = get("size");
      await page.setViewportSize({ width: 844, height: 390 });
      await until(() => !!get("size") && get("size") !== portrait);
      await page.locator(".xterm-helper-textarea").focus();
      await page.keyboard.insertText("中文");
      await btn(page, "Tab").click();
      await btn(page, "Ctrl+C").click();
      const expected = "中文\t\x03";
      await until(() => get("received") === expected);
      const rival = await page.context().newPage();
      rival.setDefaultTimeout(5000);
      await rival.goto(page.url());
      await btn(rival, "打开终端").click();
      await btn(rival, "连接").click();
      await rival.getByText(/终端正被其他页面占用/).waitFor();
      assert.equal(await rival.locator(".keys").count(), 0);
      await btn(page, "断开").click();
      await page.locator(".xterm").waitFor({ state: "detached" });
      await page.waitForTimeout(5300);
      await until(() => get("size") === "80:24");
      assert.equal(get("done"), null);
      await btn(rival, "连接").click();
      await btn(rival, "Tab").waitFor();
      assert.equal(await btn(page, "改名").count(), 0);
      assert.equal(await btn(page, "结束").count(), 0);
      await page.keyboard.type("old");
      await page.setViewportSize({ width: 320, height: 640 });
      await rival.keyboard.type("b");
      await until(() => get("received") === expected + "b");
      await rival.close();
      await page.waitForTimeout(300);
      await btn(page, "连接").click();
      await btn(page, "Tab").waitFor();
      await page.keyboard.type("c");
      await until(() => get("received") === expected + "bc");
      await btn(page, "改名").click();
      await page.locator("dialog input").fill("专用别名");
      await btn(page, "确认改名").click();
      await page.getByText("别名已更新").waitFor();
      assert.equal((await sessions())[0].title, "专用别名");
      await btn(page, "结束").click();
      assert((await page.locator("dialog").innerText()).includes(id));
      await page.getByText(/不可恢复/).waitFor();
      await btn(page, "取消").click();
      await page.locator("dialog").waitFor({ state: "hidden" });
      assert.equal((await sessions()).length, 1);
      await btn(page, "结束").click();
      await btn(page, "确认结束").click();
      await until(async () => (await sessions()).length === 0);
      await until(() => !fs.existsSync("/proc/" + get("pid")));
      fs.unlinkSync(home + "/args");
      await page.goto(new URL("/#/new", page.url()).href);
      await page.getByRole("button", { name: /Claude/ }).click();
      await page.getByLabel("名称").fill("fulltest");
      await selectDir(home);
      await page.getByLabel("权限").selectOption("full");
      await page.getByLabel("思考强度").selectOption("high");
      await btn(page, "创建专用会话").click();
      await page.getByText(/完全访问 · 跳过沙箱与审批/).waitFor();
      await btn(page, "确认创建").click();
      await until(() => get("args")?.includes("dangerously-skip-permissions"));
      assert.match(get("args"), /'--effort', 'high'/);
      await btn(page, "打开终端").click();
      await btn(page, "连接").waitFor();
      await btn(page, "连接").click();
      await btn(page, "结束").click();
      await btn(page, "确认结束").click();
      await until(async () => (await sessions()).length === 0);
      console.log("完全访问与思考强度按确认内容传给隔离夹具 CLI");
      console.log("非法目录、取消、双击创建、别名、独占结束及进程回收通过");
      console.log(
        "独立真实 PTY + 夹具 CLI：旋转、中文、Tab、Ctrl+C、竞争拒绝、断开保活、尺寸恢复、换主隔离与重连通过",
      );
    } finally {
      fs.writeFileSync(home + "/stop", "");
      if (get("received") !== null)
        await until(
          () => get("done") !== null || !fs.existsSync("/proc/" + get("pid")),
        );
    }
  };
};
