import assert from "node:assert/strict";
import { run, bundle } from "./server.mjs";
await run(async ({ browser, base, state }) => {
  const page = await browser.newPage();
  page.setDefaultTimeout(6000);
  await page.goto(base);
  await page.waitForFunction(() => !!navigator.serviceWorker.controller);
  state.broken = true;
  const result = await page.evaluate(async () => {
    const reg = await navigator.serviceWorker.ready;
    return new Promise((resolve, reject) => {
      reg.onupdatefound = () => {
        const worker = reg.installing;
        worker.onstatechange = () => {
          if (["redundant", "activated"].includes(worker.state))
            resolve(worker.state);
        };
      };
      reg.update().catch(reject);
      setTimeout(() => reject(Error("升级超时")), 6000);
    });
  });
  assert.equal(result, "redundant");
  await page.context().setOffline(true);
  await page.reload();
  assert.equal(
    await page.locator("meta[name=jmux-revision]").getAttribute("content"),
    bundle.revision,
  );
  await page.waitForFunction(
    () => !!document.querySelector("#app")?.children.length,
  );
  assert.deepEqual(await page.evaluate(() => caches.keys()), [
    `jmux-${bundle.version}-${bundle.revision}`,
  ]);
  await page.context().setOffline(false);
  state.revision = "incompatible";
  await page.reload();
  await page
    .getByText(/版本已更新|Update available/)
    .first()
    .waitFor();
  const reload = page.getByRole("button", {name: /重新加载/});
  assert(await reload.isVisible());
  assert.deepEqual(state.writes, []);
  state.revision = bundle.revision;
  await reload.click();
  await page.waitForFunction(() => !!document.querySelector("#app")?.children.length);
  assert.deepEqual(
    await page.locator("meta[name=jmux-revision]").getAttribute("content"),
    bundle.revision,
  );
  assert(state.writes.includes("/reload"));
  console.log("升级中断、离线缓存、不兼容禁写及一键强制刷新通过");
});
