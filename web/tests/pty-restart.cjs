const fs = require("node:fs");
const assert = require("node:assert/strict");

module.exports = async ({ page, home, until, unit, restart }) => {
  for (const cli of ["claude", "codex"]) {
    fs.writeFileSync(
      home + "/" + cli,
      `#!/usr/bin/python3
import os,signal,sys,tty
signal.alarm(60)
name=os.path.basename(sys.argv[0])
tty.setraw(0)
os.write(1,("READY-"+name).encode())
open(name+'.pid','w').write(str(os.getpid()))
with open(name+'.log','ab',buffering=0) as log:
    while True:
        data=os.read(0,4096)
        if not data: break
        log.write(data)
        os.write(1,data)
`,
      { mode: 0o700 },
    );
  }
  const ids = await page.evaluate(async () => {
    const server = await (await fetch("/api/jmux/capabilities")).json();
    const ids = [];
    for (const cli of ["claude", "codex"]) {
      const res = await fetch("/api/providers/dedicated", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-JMux-Protocol": "2",
          "X-JMux-Assets": server.assetRevision,
          "X-JMux-Boot": server.bootId,
        },
        body: JSON.stringify({
          cli,
          name: cli + "test",
          permission: "restricted",
          cwd: "~",
          operationId: crypto.randomUUID(),
        }),
      });
      if (!res.ok) throw Error(await res.text());
      ids.push((await res.json()).data.id);
    }
    return ids;
  });
  if (process.env.JMUX_LIMIT_TEST) {
    const result = await page.evaluate(async () => {
      const server = await (await fetch("/api/jmux/capabilities")).json();
      for (let n=3;n<=17;n++) {
        const r = await fetch("/api/providers/dedicated", {
          method:"POST",
          headers:{"Content-Type":"application/json","X-JMux-Protocol":"2","X-JMux-Assets":server.assetRevision,"X-JMux-Boot":server.bootId},
          body:JSON.stringify({cli:"codex",kind:"terminal",name:"项目"+n,cwd:"~",operationId:crypto.randomUUID()}),
        });
        if (!r.ok) return {index:n, status:r.status, ...await r.json()};
      }
    });
    assert.equal(result.index,17);
    assert.equal(result.status,409);
    assert.equal(result.code,"PTY_LIMIT_REACHED");
    assert.equal(result.limit,16);
    assert.equal(result.active,16);
    await page.reload();
    await page.getByText(/专用终端已达上限.*16\/16/).waitFor();
    await page.goto(new URL("/#/new/codex-terminal",page.url()).href);
    const btn = name => page.getByRole("button",{name,exact:true});
    await btn("创建专用会话").click();
    await btn("确认创建").click();
    await page.getByRole("main").getByText(/专用终端已达上限.*16\/16/).waitFor();
    assert(await btn("创建专用会话").isEnabled());
    console.log("独立夹具 16 个终端全部成功，第 17 个明确拒绝并显示 16/16");
    return;
  }
  const read = (name) => fs.readFileSync(home + "/" + name, "utf8");
  await until(() => fs.existsSync(home + "/codex.pid"));
  const pids = [read("claude.pid"), read("codex.pid")];
  if (unit)
    for (const [i, pid] of pids.entries()) {
      assert(
        fs
          .readFileSync("/proc/" + pid + "/cgroup", "utf8")
          .includes("jmux-pty-" + ids[i] + ".scope"),
      );
    }
  let replay = "";
  page.on("websocket", (socket) => {
    if (new URL(socket.url()).pathname === "/shell") {
      socket.on("framereceived", ({ payload }) => {
        if (Buffer.isBuffer(payload)) replay += payload.toString();
      });
    }
  });
  const button = (name) => page.getByRole("button", { name, exact: true });
  const attach = async (id) => {
    await page.evaluate((id) => {
      location.hash = "/dedicated/" + id + "/terminal";
    }, id);
    await button("Tab").waitFor();
  };
  await attach(ids[0]);
  await button("Tab").click();
  await until(() => read("claude.log") === "\t");
  await until(() => replay.includes("READY-claude"));
  replay = "";
  await restart();
  await until(async () => {
    const rows = await page.evaluate(
      async () =>
        (await (await fetch("/api/providers/dedicated")).json()).sessions,
    );
    return ids.every((id) => rows.some((row) => row.id === id));
  });
  await until(() => replay.includes("READY-claude"));
  await button("Tab").waitFor();
  await button("Tab").click();
  await until(() => read("claude.log") === "\t\t");
  assert.deepEqual([read("claude.pid"), read("codex.pid")], pids);
  for (const [i, pid] of pids.entries()) {
    if (i) {
      await attach(ids[i]);
      await until(() => replay.includes("READY-codex"));
    }
    await button("结束").click();
    await button("确认结束").click();
    await until(() => !fs.existsSync("/proc/" + pid));
    await until(() => !fs.existsSync(home + "/.jmux/pty/" + ids[i] + ".sock"));
  }
  const remaining = await page.evaluate(
    async () =>
      (await (await fetch("/api/providers/dedicated")).json()).sessions,
  );
  assert.deepEqual(remaining, []);
  console.log(
    "服务重启后两个原进程存活，输出回放正常，原页面恢复输入，显式结束回收进程和套接字",
  );
};
