const assert = require("node:assert/strict"),
  { once } = require("node:events");
module.exports = async ({
  page,
  context,
  bin,
  start,
  service,
  port,
  until,
}) => {
  const legacy = process.env.JMUX_LEGACY_BIN;
  assert(legacy && legacy.startsWith("/"));
  const info = () =>
    page.evaluate(async () => (await fetch("/api/jmux/capabilities")).json());
  const first = await info();
  assert(first.capabilities.preferences);
  async function restart(child, path) {
    const exit = once(child, "exit");
    child.kill();
    await exit;
    const next = start(path, ["start"]);
    await until(() =>
      fetch("http://127.0.0.1:" + port + "/health")
        .then((r) => r.ok)
        .catch(() => false),
    );
    return next;
  }
  async function stale(s) {
    assert.equal(
      await page.evaluate(
        async (s) =>
          (
            await fetch("/api/settings/notification-preferences", {
              method: "PUT",
              headers: {
                "Content-Type": "application/json",
                "X-JMux-Assets": s.assetRevision,
                "X-JMux-Protocol": "2",
                "X-JMux-Boot": s.bootId,
              },
              body: JSON.stringify({
                events: { stop: true },
                operationId: crypto.randomUUID(),
              }),
            })
          ).status,
        s,
      ),
      409,
    );
  }
  async function update(s) {
    await page.evaluate(async () => {
      const change = new Promise((resolve, reject) => {
        const timer = setTimeout(
          () => reject(Error("controller timeout")),
          7000,
        );
        navigator.serviceWorker.addEventListener(
          "controllerchange",
          () => {
            clearTimeout(timer);
            resolve();
          },
          { once: true },
        );
      });
      await (await navigator.serviceWorker.ready).update();
      await change;
    });
    await page.waitForFunction(async (rev) => {
      const keys = await caches.keys();
      return keys.length === 1 && keys[0].endsWith(rev);
    }, s.assetRevision);
    await context.clearCookies();
    await page.reload();
    await page.waitForFunction(async (rev) => {
      const keys = await caches.keys();
      return keys.length === 1 && keys[0].endsWith(rev);
    }, s.assetRevision);
  }
  const old = await restart(service, legacy);
  const second = await info();
  assert.notEqual(first.assetRevision, second.assetRevision);
  await stale(first);
  await update(second);
  await page.click("#login");
  await page.locator("nav").waitFor();
  assert.equal((await info()).assetRevision, second.assetRevision);
  await restart(old, bin);
  await stale(second);
  const third = await info();
  assert.equal(third.assetRevision, first.assetRevision);
  await stale(first);
  await update(third);
  await page.click("#pair-go");
  await page.locator(".frame nav").waitFor();
  assert.equal((await info()).assetRevision, first.assetRevision);
  console.log(
    "同域同库：候选→旧版→候选，真实 SW 更新、两次通行密钥再认证，跨修订及同修订旧 boot 三次写入均 409",
  );
};
