import assert from "node:assert/strict";
import { run, bundle } from "./server.mjs";
await run(async ({ browser, base, state }) => {
  const page = await browser.newPage({ locale: 'zh-CN', viewport: { width: 390, height: 844 } });
  page.setDefaultTimeout(6000);
  await page.goto(base + '/#/list');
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
  await page.getByRole('button', {name:'重新连接'}).waitFor();
  assert.deepEqual(await page.evaluate(() => caches.keys()), [
    `jmux-${bundle.version}-${bundle.revision}`,
  ]);
  await page.context().setOffline(false);
  state.badInfo = true;
  await page.reload();
  await page.getByRole('heading', {name:'暂时无法连接 JMux'}).waitFor();
  assert.equal(await page.locator('.reload-button').count(), 0);
  state.badInfo = false;
  state.revision = "incompatible";
  await page.getByRole('button', {name:'重新连接'}).click();
  await page.getByRole('heading', {name:'JMux 版本已更新'}).waitFor();
  const reload = page.getByRole("button", {name: /重新加载/});
  assert(await reload.isVisible());
  for (const [width, height] of [[320,568], [740,320], [390,844]]) {
    await page.setViewportSize({width,height});
    const box = await reload.boundingBox();
    assert(box.height >= 44 && box.y + box.height <= height && box.width > 210);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }
  await page.context().setOffline(true);
  await reload.click();
  await page.getByText(/请检查网络后重试/).waitFor();
  assert(await reload.isEnabled());
  await page.context().setOffline(false);
  assert.deepEqual(state.writes, []);
  state.revision = bundle.revision;
  await reload.click();
  await page.locator('.frame nav').waitFor();
  assert.equal(new URL(page.url()).hash, '#/list');
  assert.deepEqual(
    await page.locator("meta[name=jmux-revision]").getAttribute("content"),
    bundle.revision,
  );
  assert.deepEqual(state.writes,["/reload"]);
  state.revision = 'new-build';
  await page.evaluate(() => localStorage.setItem('jmux.ui.locale','en'));
  await page.emulateMedia({colorScheme:'dark'});
  await page.reload();
  await page.getByRole('button',{name:'Reload page'}).waitFor();
  assert.equal(await page.locator('html').getAttribute('lang'), 'en');
  assert.equal(await page.locator('.frame').count(), 0);
  console.log("升级中断、离线缓存、故障区分、移动布局、中英文、深色模式和原路刷新通过");
}, (path, req, res, state) => {
  if (path.endsWith('/capabilities') && state.badInfo) {
    res.statusCode = 503;
    return { error: 'unavailable' };
  }
});
