import assert from "node:assert/strict";
import { run } from "./server.mjs";

const claude = {id:"demo", claudeSessionId:"demo", provider:"claude", title:"附件测试", cwd:"/demo"};
const file = name => ({name, mimeType:"text/plain", buffer:Buffer.from("test")});

async function checkAttachments(page) {
  const input = page.getByLabel("添加文件", {exact:true});
  const selection = page.locator(".selection");
  assert.equal(await input.getAttribute("type"), "file");
  const box = await input.boundingBox();
  assert(box && box.width >= 44 && box.height >= 44, "原生文件控件应覆盖整个触摸区域");

  async function choose(files) {
    await page.evaluate(() => { window.tappedFileInput = false; });
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), input.tap()]);
    assert.equal(await page.evaluate(() => window.tappedFileInput), true);
    assert(chooser.isMultiple());
    if (files === null) await chooser.element().dispatchEvent("cancel", {bubbles:true});
    else await chooser.setFiles(files);
  }

  async function checkFiles(names) {
    assert.deepEqual(await selection.locator("button span").allTextContents(), names);
    assert.equal(await input.evaluate(el => el.files.length), 0, "必须清空原生选择，才能再次选择同一文件");
    if (!names.length) assert(await selection.isHidden(), "移除后不应残留附件栏");
  }

  async function cross(name) {
    const label = "移除" + name;
    const button = page.getByRole("button", {name:label, exact:true});
    await button.scrollIntoViewIfNeeded();
    // 按实际 × 字形取点，点击按钮中心无法发现文件名溢出导致的误删。
    const point = await button.evaluate(el => {
      const text = el.lastChild;
      const index = text.textContent.lastIndexOf("×");
      const range = document.createRange();
      range.setStart(text, index);
      range.setEnd(text, index + 1);
      const mark = range.getBoundingClientRect(), bounds = el.getBoundingClientRect();
      const x = mark.left + mark.width / 2, y = mark.top + mark.height / 2;
      return {
        x, y,
        inside: mark.left >= bounds.left && mark.right <= bounds.right,
        hit: document.elementFromPoint(x, y)?.closest("button")?.getAttribute("aria-label"),
      };
    });
    assert.equal(point.hit, label, `${name} 的 × 必须命中自己的移除按钮`);
    assert(point.inside, `${name} 的 × 不应溢出按钮`);
    return point;
  }

  const names = [
    ...[1, 2, 3].map(n => `2026-12-23-report-${n}.txt`),
    "归档材料".repeat(15) + ".txt",
  ];
  const first = file(names[0]);
  await choose(first);
  await checkFiles([first.name]);
  // 分别模拟系统取消事件和返回空文件列表，两种情况都不能丢掉已选附件。
  await choose(null);
  await checkFiles([first.name]);
  await choose([]);
  await checkFiles([first.name]);
  await selection.getByRole("button").tap();
  await checkFiles([]);
  await choose(first);
  await checkFiles([first.name]);
  await choose(names.slice(1).map(file));
  await checkFiles(names);

  for (const name of names) await cross(name);
  let remaining = names;
  for (const name of [names[1], names[3], names[0], names[2]]) {
    const {x, y} = await cross(name);
    await page.touchscreen.tap(x, y);
    remaining = remaining.filter(item => item !== name);
    await checkFiles(remaining);
  }
}

await run(async ({browser, base, state}) => {
  for (const platform of ["standalone-flag", "display-mode"]) {
    const page = await browser.newPage({locale:"zh-CN", hasTouch:true, isMobile:true, viewport:{width:390,height:844}});
    await page.addInitScript(platform => {
      if (platform === "standalone-flag") Object.defineProperty(navigator,"standalone",{value:true});
      else {
        const media = window.matchMedia.bind(window);
        window.matchMedia = query => {
          const value = media(query);
          if (query === "(display-mode: standalone)") Object.defineProperty(value,"matches",{value:true});
          return value;
        };
      }
      window.scriptedKeyboardRequests = 0;
      Object.defineProperty(navigator,"virtualKeyboard",{value:Object.assign(new EventTarget(),{
        show() { window.scriptedKeyboardRequests++; },
      })});
      const invoke = HTMLInputElement.prototype.click;
      HTMLInputElement.prototype.click = function() {
        if (this.type === "file") throw new Error("File input must receive the original native tap");
        return invoke.call(this);
      };
      HTMLInputElement.prototype.showPicker = () => { throw new Error("Installed mode must use the native hit target"); };
      window.tappedFileInput = false;
      document.addEventListener("click", e => {
        if (e.isTrusted && e.target instanceof HTMLInputElement && e.target.type === "file") window.tappedFileInput = true;
      },true);
    },platform);
    await page.routeWebSocket("**/ws", ws => {
      ws.onMessage(() => ws.send(JSON.stringify({kind:"task.snapshot",revision:1,threadId:"one"})));
      ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"demo"}));
    });
    await page.goto(base + "/#/codex-task/one");
    await page.locator("[data-phase=live]").waitFor();
    assert.equal(await page.locator(".frame").evaluate(e => getComputedStyle(e).position),"relative");
    const editor = page.locator("#msg");
    await editor.tap();
    assert(await editor.evaluate(e => e === document.activeElement));
    assert.equal(await page.evaluate(() => window.scriptedKeyboardRequests),0);
    const geometry = height => page.evaluate(h => Object.defineProperty(visualViewport,"height",{configurable:true,value:h}),height);
    const bottom = height => page.waitForFunction(h => Math.abs(document.querySelector(".composer").getBoundingClientRect().bottom-h)<2,height);
    await geometry(478); // Intentionally no events: installed mode polls only when editing.
    await bottom(478);
    await page.keyboard.insertText("原生输入法草稿");
    await geometry(844);
    await bottom(844);
    assert.equal(await editor.inputValue(),"原生输入法草稿");
    await page.getByRole("button",{name:"键盘遮挡？手动避让"}).tap();
    await page.locator("html[data-keyboard-assist]").waitFor({state:"attached"});
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow")));
    await bottom(844);
    assert.equal(await page.locator("html[data-keyboard-assist]").count(),0);
    await checkAttachments(page);
    assert.equal(await editor.inputValue(),"原生输入法草稿");

    let terminal;
    await page.routeWebSocket("**/shell", ws => {
      terminal = ws;
      ws.onMessage(raw => {
        if (JSON.parse(raw).type !== "init") return;
        ws.send(JSON.stringify({type:"ready", sessionId:claude.id}));
        ws.send(Buffer.from(platform === "standalone-flag" ? "❯ \r\n? for shortcuts\r\n" : "❯\u00a0 \r\n────────────────\r\n  ⏸ plan mode on (shift+tab to cycle)\r\n"));
      });
    });
    await page.goto(base + "/#/dedicated/" + claude.id);
    await page.getByText("已连接 Claude", {exact:true}).waitFor();
    const claudeEditor = page.getByLabel("消息", {exact:true});
    await claudeEditor.fill("Claude 草稿");
    const send = page.getByRole("button", {name:"发送", exact:true});
    await page.locator(".dedicated-toolbar .primary:enabled").waitFor();
    terminal.send(Buffer.from("\x1b[2J\x1b[H❯ \r\n⏸ plan mode on (shift+tab to cycle) · esc to interrupt\r\n"));
    await page.locator(".dedicated-toolbar .primary:disabled").waitFor();
    assert(await send.isDisabled());
    terminal.send(Buffer.from("\x1b[2J\x1b[H❯ \r\n? for shortcuts\r\n"));
    await page.locator(".dedicated-toolbar .primary:enabled").waitFor();
    await checkAttachments(page);
    assert.equal(await claudeEditor.inputValue(), "Claude 草稿");
    await page.close();
  }
  assert.deepEqual(state.writes.filter(path => !path.endsWith("/release")), []);
  console.log("两种安装模式下 Codex、Claude 原生文件选择、取消重选、多附件触摸移除及键盘与草稿恢复通过");
}, (path, req, res, state) => {
  if (path.endsWith("/capabilities")) return {protocolVersion:2,assetRevision:state.revision,bootId:"demo",capabilities:{taskWrite:true,terminalWrite:true,upload:true}};
  if (path.endsWith("/dedicated")) return {sessions:[claude]};
  if (path.endsWith("/demo/history")) return {session:claude,messages:[],hasMore:false,cursorLost:false};
  if (path.endsWith("/one")) return {id:"one",title:"安装模式输入",cwd:"/demo",revision:1,attachment:"v",status:"idle",activeTurnId:null,lastStoredTurnId:"turn",prompts:[],messages:[],actions:["send"]};
  if (path.endsWith("/models")) return {models:[]};
  if (path.endsWith("/release")) return {};
});
