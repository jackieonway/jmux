import assert from "node:assert/strict";
import { run } from "./server.mjs";

await run(async ({ browser, base }) => {
  const p = await browser.newPage({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });
  p.setDefaultTimeout(5000);
  function mockSocket(ws) {
    ws.onMessage(() => ws.send(JSON.stringify({ kind: "task.snapshot", revision: 1, threadId: "one" })));
    ws.send(JSON.stringify({ type: "server_hello", protocolVersion: 2, bootId: "demo" }));
  }
  await p.routeWebSocket("**/ws", mockSocket);
  await p.addInitScript(() => Object.defineProperty(navigator, "virtualKeyboard", { value: Object.assign(new EventTarget(), {
    overlaysContent: false,
    show() { window.keyboardRequests = (window.keyboardRequests || 0) + 1; },
    hide() { this.boundingRect = new DOMRect(0, innerHeight, innerWidth, 0); this.dispatchEvent(new Event("geometrychange")); },
  }) }));
  await p.goto(base + "/#/codex-task/one");
  await p.locator("[data-phase=live]").waitFor();
  await p.fill("#msg", "可见内容");
  await p.locator("#msg").tap();
  assert(await p.evaluate(() => window.keyboardRequests > 0), "原生键盘请求应来自可信点击");
  const before = await p.locator("#msg").boundingBox();
  assert(before && before.y + before.height <= 844);
  // 仅有焦点不应抬起输入栏。系统返回键收起键盘时不会触发 blur。
  await p.waitForTimeout(600);
  assert.deepEqual(await p.locator("#msg").boundingBox(), before);
  assert.match(await p.locator('meta[name="viewport"]').getAttribute("content"), /interactive-widget=resizes-content/);
  assert.equal(await p.evaluate(() => navigator.virtualKeyboard.overlaysContent), false, "不能主动禁止浏览器缩小布局");
  for (const height of [305, 401, 0, 358, 0]) {
    await p.evaluate(h => {
      navigator.virtualKeyboard.boundingRect = new DOMRect(0, 844 - h, 390, h);
      navigator.virtualKeyboard.dispatchEvent(new Event("geometrychange"));
    }, height);
    const bar = await p.locator(".composer").boundingBox();
    assert(Math.abs(bar.y + bar.height - (844 - height)) < 2);
    assert(await p.locator("#msg").evaluate(el => el === document.activeElement));
  }
  await p.waitForTimeout(600);
  assert.deepEqual(await p.locator("#msg").boundingBox(), before);
  await p.locator("#msg").blur();
  assert.equal(await p.evaluate(() => navigator.virtualKeyboard.overlaysContent), false);
  await p.locator("#msg").focus();
  async function check(top, height, keyboard = 0) {
    await p.evaluate(({ top, height, keyboard }) => {
      const vv = window.visualViewport;
      Object.defineProperties(vv, {
        height: { configurable: true, value: height },
        offsetTop: { configurable: true, value: top },
      });
      navigator.virtualKeyboard.boundingRect = new DOMRect(0, 844 - keyboard, 390, keyboard);
      vv.dispatchEvent(new Event("resize"));
      vv.dispatchEvent(new Event("scroll"));
      navigator.virtualKeyboard.dispatchEvent(new Event("geometrychange"));
    }, { top, height, keyboard });
    const frame = await p.locator(".frame").boundingBox();
    const msg = await p.locator("#msg").boundingBox();
    const bottom = Math.min(top + height, 844 - keyboard);
    assert(Math.abs(frame.y - top) < 2, `页面顶部 ${frame.y}，期望 ${top}`);
    assert(Math.abs(frame.y + frame.height - bottom) < 2, `页面底部应为 ${bottom}`);
    const composer = await p.locator(".composer").boundingBox();
    assert(Math.abs(composer.y + composer.height - bottom) < 2, "输入栏应贴近键盘上沿");
    assert(msg.y >= top && msg.y + msg.height <= bottom + 1, "输入框应完整可见");
  }
  await check(0, 500);
  await p.waitForTimeout(550);
  await check(120, 500);
  await check(0, 844, 340);
  await check(0, 504, 340);
  await check(0, 844);
  await check(0, 844, 330);
  await p.locator(".keyboard-assist").getByRole("button", {name:/Dismiss|收起键盘/}).tap();
  await p.locator(".keyboard-assist").waitFor({state:"hidden"});
  assert.equal(await p.locator(".composer").evaluate(el => Math.round(el.getBoundingClientRect().bottom)), 844);
  assert(!await p.locator("#msg").evaluate(el => el === document.activeElement));
  await p.evaluate(() => {
    delete window.visualViewport.height;
    delete window.visualViewport.offsetTop;
  });
  for (const height of [420, 844]) {
    await p.setViewportSize({ width: 390, height });
    await p.waitForFunction(h => Math.abs(document.querySelector(".frame").getBoundingClientRect().bottom - h) < 2, height);
    const msg = await p.locator("#msg").boundingBox();
    assert(msg.y >= 0 && msg.y + msg.height <= height);
  }
  // 无 VirtualKeyboard API 时，仅依靠可视视口事件，不改变输入焦点。
  const visual = await browser.newPage({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });
  visual.setDefaultTimeout(5000);
  await visual.addInitScript(() => Object.defineProperty(navigator, "virtualKeyboard", { value: undefined }));
  await visual.routeWebSocket("**/ws", mockSocket);
  await visual.goto(base + "/#/codex-task/one");
  await visual.locator("[data-phase=live]").waitFor();
  await visual.fill("#msg", "保持焦点");
  for (const height of [520, 415, 844]) {
    await visual.evaluate(h => {
      Object.defineProperty(visualViewport, "height", { configurable: true, value: h });
      visualViewport.dispatchEvent(new Event("resize"));
    }, height);
    const bar = await visual.locator(".composer").boundingBox();
    assert(Math.abs(bar.y + bar.height - height) < 2);
  }
  // 模拟安卓输入法更新候选栏，页面仅在输入事件后能读到变化后的高度。
  await visual.waitForTimeout(800);
  await visual.evaluate(() => Object.defineProperty(visualViewport, "height", { configurable: true, value: 458 }));
  const cdp = await visual.context().newCDPSession(visual);
  await cdp.send("Input.imeSetComposition", { text: "shuru", selectionStart: 5, selectionEnd: 5 });
  await visual.waitForFunction(() => Math.abs(document.querySelector(".composer").getBoundingClientRect().bottom - 458) < 2);
  assert(await visual.locator("#msg").evaluate(el => el === document.activeElement && el.getBoundingClientRect().bottom <= 458));
  await cdp.send("Input.insertText", { text: "输入" });
  await visual.evaluate(() => {
    delete visualViewport.height;
    visualViewport.dispatchEvent(new Event("resize"));
  });
  await visual.waitForFunction(() => Math.abs(document.querySelector(".composer").getBoundingClientRect().bottom - 844) < 2);
  // 键盘收起未失焦，再次点击时视口数据晚于触摸事件且没有单独的 resize。
  await visual.locator("#msg").tap();
  await visual.waitForTimeout(60);
  await visual.evaluate(() => Object.defineProperty(visualViewport, "height", { configurable: true, value: 491 }));
  await visual.waitForFunction(() => Math.abs(document.querySelector(".composer").getBoundingClientRect().bottom - 491) < 2);
  await visual.close();
  // iOS 可能在可见视口偏移仍为零时滚动文档，用用户的视口数据覆盖这个场景。
  for (const standalone of [false, true]) {
    const ios = await browser.newPage({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 797 } });
    await ios.addInitScript(installed => {
      Object.defineProperties(navigator, {
        platform: { value: "iPhone" },
        standalone: { value: installed },
        virtualKeyboard: { value: undefined },
      });
    }, standalone);
    await ios.routeWebSocket("**/ws", mockSocket);
    await ios.goto(base + "/#/codex-task/one");
    await ios.locator("[data-phase=live]").waitFor();
    const input = ios.locator("#msg");
    await input.fill("保留 iOS 输入草稿");
    await ios.evaluate(() => {
      document.body.style.minHeight = "1200px";
      window.scrollTo(0, 230);
      Object.defineProperties(visualViewport, {
        height: { configurable: true, value: 400 },
        offsetTop: { configurable: true, value: 0 },
      });
      visualViewport.dispatchEvent(new Event("resize"));
    });
    await ios.waitForFunction(() => {
      const footer = document.querySelector(".conversation footer").getBoundingClientRect();
      const frame = document.querySelector(".frame").getBoundingClientRect();
      return scrollY === 230 && Math.abs(frame.top) < 2 && Math.abs(footer.bottom - 400) < 2;
    });
    await ios.evaluate(() => window.scrollTo(0, 180));
    await ios.waitForFunction(() => {
      const composer = document.querySelector(".composer").getBoundingClientRect();
      return scrollY === 180 && Math.abs(composer.bottom - 400) < 2;
    });
    await ios.evaluate(() => {
      document.body.style.removeProperty("min-height");
      window.scrollTo(0, 0);
      delete visualViewport.height;
      visualViewport.dispatchEvent(new Event("resize"));
    });
    await ios.waitForFunction(() => Math.abs(document.querySelector(".frame").getBoundingClientRect().bottom - 797) < 2);
    assert.equal(await input.inputValue(), "保留 iOS 输入草稿");
    assert(await input.evaluate(el => el === document.activeElement));
    await ios.close();
  }
  // 按手机截图的可用高度比例覆盖底部，但故意不修改任何浏览器尺寸或触发 resize。
  const stuck = await browser.newPage({ locale: "zh-CN", hasTouch: true, isMobile: true, viewport: { width: 370, height: 760 } });
  stuck.setDefaultTimeout(4000);
  await stuck.routeWebSocket("**/ws", mockSocket);
  await stuck.goto(base + "/#/codex-task/one");
  await stuck.locator("[data-phase=live]").waitFor();
  const input = stuck.locator("#msg");
  const assist = stuck.locator(".keyboard-assist");
  const bottom = () => stuck.locator(".composer").evaluate(el => el.getBoundingClientRect().bottom);
  const overlay = await stuck.addStyleTag({ content: `body:after {
    content: "模拟输入法"; position:fixed; inset:464px 0 0; z-index:999;
    text-align:center; background:#ddd; padding-top:24px;
  }` });
  await overlay.evaluate(el => el.sheet.disabled = true);
  await input.tap();
  assert.equal(await bottom(), 760, "仅点击输入框不应制造键盘留白");
  await stuck.getByRole("button",{name:"键盘遮挡？手动避让"}).tap();
  await overlay.evaluate(el => el.sheet.disabled = false);
  await assist.waitFor();
  await stuck.keyboard.insertText("正在输入中文");
  const original = await bottom();
  assert(original <= 464);
  for (const el of [input, stuck.locator("#send")]) {
    assert(await el.evaluate(node => {
      const box = node.getBoundingClientRect();
      return box.top > 0 && box.bottom <= 464 && document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === node;
    }), "输入和发送控件均应位于遮挡层上方");
  }
  await assist.getByText("上移").tap();
  assert.equal(await bottom(), original - 24);
  await assist.getByText("下移").tap();
  assert.equal(await bottom(), original);
  await assist.getByText("下移").tap();
  assert.equal(await bottom(), original + 24);
  assert(await input.evaluate(el => document.activeElement === el));
  // 展开/收起不能让键盘失焦，长草稿也必须能看到文字和发送按钮。
  await stuck.getByRole("button", { name: "展开输入框" }).tap();
  await stuck.keyboard.insertText("\n多行输入".repeat(12));
  await stuck.waitForFunction(() => document.querySelector("#msg").clientHeight > 100);
  assert(await input.evaluate(el => document.activeElement === el && el.getBoundingClientRect().bottom <= 464));
  assert(await bottom() <= 464);
  await stuck.getByRole("button", { name: "收起输入框" }).tap();
  await input.fill("正在输入中文");
  await assist.getByText("收起键盘").tap();
  await overlay.evaluate(el => el.remove());
  await assist.waitFor({state:"hidden"});
  assert.equal(await bottom(), 760);
  assert.equal(await input.inputValue(), "正在输入中文");
  await input.tap();
  await stuck.getByRole("button",{name:"键盘遮挡？手动避让"}).tap();
  await assist.waitFor();
  assert.equal(await bottom(), original + 24, "保留用户微调");
  // 先出现补偿，随后系统才缩小布局，不能二次扣减或在收起后再次抬起。
  await stuck.setViewportSize({width:370,height:431});
  await stuck.locator("html:not([data-keyboard-assist])").waitFor({state:"attached"});
  assert(await assist.getByText("收起键盘").isVisible());
  assert.equal(await bottom(), 431);
  await stuck.setViewportSize({width:370,height:760});
  await stuck.waitForTimeout(850);
  assert.equal(await bottom(), 760);
  await assist.waitFor({state:"hidden"});
  assert(await input.evaluate(el => document.activeElement === el));
  await input.tap();
  await stuck.getByRole("button",{name:"键盘遮挡？手动避让"}).tap();
  await assist.waitFor();
  await stuck.locator(".conversation main").tap();
  await assist.waitFor({state:"hidden"});
  assert.equal(await bottom(), 760);
  await input.tap();
  await stuck.getByRole("button",{name:"键盘遮挡？手动避让"}).tap();
  await assist.waitFor();
  const [request] = await Promise.all([
    stuck.waitForRequest(req => req.url().endsWith("/one/messages")),
    stuck.locator("#send").tap(),
  ]);
  assert.equal(request.postDataJSON().text, "正在输入中文");
  await stuck.goto(base + "/#/settings");
  await stuck.getByText("键盘布局诊断").click();
  assert.match(await stuck.locator("details.card code").innerText(), /760 \/ 760 \/ 0 \/ 0 \/ 457/);
  await stuck.close();
  console.log("键盘弹出、视口平移、无尺寸通知的遮挡、手动校准、迟到的原生缩放及收起检查通过");
}, (path, req, res, state) => {
  if (path.endsWith("capabilities")) return { protocolVersion: 2, assetRevision: state.revision, bootId: "demo", capabilities: { taskWrite: true } };
  if (path.endsWith("/one")) return { id: "one", title: "测试", cwd: "/demo", revision: 1, attachment: "v", status: "idle", activeTurnId: null, lastStoredTurnId: "turn", actions: ["send"], prompts: [], messages: [] };
  if (path.endsWith("/one/messages")) { res.writeHead(204); res.end(); return false; }
  if (path.endsWith("/models")) return { models: [] };
  if (path.endsWith("/release")) return {};
});
