import { run } from "./server.mjs";
import assert from "node:assert/strict";
import { validFiles, validSkills, payload } from "../src/features/input.ts";
const MiB = 1024 * 1024;
const file = (size = 10 * MiB) => ({ type: "image/png", name: "test.png", size });
assert(validFiles(Array(4).fill(file())));
assert(!validFiles(Array(5).fill(file())));
assert(!validFiles([file(10 * MiB + 1)]));
assert(validFiles([{ type: "application/pdf", name: "report.pdf", size: 1 }]));
assert(!validFiles([{ type: "text/plain", name: "../bad", size: 1 }]));
const ids = Array.from({ length: 9 }, (_, i) => String(i));
assert(validSkills(ids.slice(0, 8)) && !validSkills(ids));
const s = "x".repeat(25 * MiB - 8);
assert.equal(payload({ s }).length, 25 * MiB);
assert.throws(() => payload({ s: s + "x" }));
let data, late, attachment = "one";
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      hasTouch: true,
      isMobile: true,
      viewport: { width: 390, height: 844 },
    });
    p.setDefaultTimeout(4500);
    await p.addInitScript(() => {
      window.urls = new Set();
      const add = URL.createObjectURL,
        del = URL.revokeObjectURL;
      URL.createObjectURL = (f) => {
        const url = add(f);
        window.urls.add(url);
        return url;
      };
      URL.revokeObjectURL = (u) => {
        window.urls.delete(u);
        del(u);
      };
    });
    await p.routeWebSocket("**/ws", (ws) => {
      ws.onMessage((raw) => {
        const sub = JSON.parse(raw);
        ws.send(
          JSON.stringify({
            threadId: sub.threadId,
            revision: 1,
            kind: "task.snapshot",
          }),
        );
      });
      ws.send(
        JSON.stringify({
          type: "server_hello",
          bootId: "demo",
          protocolVersion: 2,
        }),
      );
    });
    const button = (name) => p.getByRole("button", { name, exact: true });
    const ready = () => p.locator("[data-phase=live]").waitFor();
    const go = async (id) => {
      await p.goto(base + "/#/codex-task/" + id);
      await p
        .locator(`[data-target=${id}][data-route=codex-task] [data-phase=live]`)
        .waitFor();
    };
    await go("one");
    await p.setViewportSize({width:320,height:844});
    const toolbar = p.locator(".composer-actions");
    const controls = await toolbar.locator(".native-file-picker, .toolrow > button, #send").evaluateAll(elements =>
      elements.map(el => el.getBoundingClientRect().toJSON()));
    assert.equal(controls.length, 4);
    assert(controls.every((rect, i) =>
      rect.width >= 44 && rect.height >= 44 &&
      (!i || (Math.abs(rect.top - controls[i - 1].top) <= 2 && rect.left - controls[i - 1].right >= 8))));
    const expand = await button("展开输入框").boundingBox();
    assert(expand.width >= 44 && expand.height >= 44 && expand.y + expand.height < controls[0].top);
    await p.setViewportSize({width:390,height:844});
    await p.fill("#msg", "拼音");
    await p.dispatchEvent("#msg", "compositionstart");
    await p.press("#msg", "Enter");
    assert.equal(state.writes.length, 0);
    await p.dispatchEvent("#msg", "compositionend");
    await p.fill("#msg", "短内容");
    const h = await p.locator("#msg").evaluate((e) => e.offsetHeight);
    await button("展开输入框").click();
    assert((await p.locator("#msg").evaluate((e) => e.offsetHeight)) > h);
    await button("收起输入框").click();
    assert.equal(await p.locator("#msg").evaluate((e) => e.offsetHeight), h);
    await p.fill("#msg", "稿");
    await button("文件").click();
    await button("dir/").click();
    await button("↑ /demo/dir").click();
    await button("next.txt").waitFor();
    late?.();
    await p.waitForTimeout(130);
    assert.equal(await p.getByText("bad.txt").count(), 0);
    assert.equal(await p.getByText(/evil/).count(), 0);
    await button("next.txt").click();
    await p.getByText("示例文件内容").waitFor();
    await button("插入引用").click();
    await p.locator("dialog").waitFor({ state: "hidden" });
    assert((await p.inputValue("#msg")).includes("@next.txt"));
    await button("技能与命令").click();
    const palette = p.getByRole("region", {name:"技能与命令"});
    await palette.getByRole("button", {name:/内置命令/}).click();
    await palette.getByRole("searchbox").fill("compact");
    assert.equal(await palette.locator(".palette-row").count(),1);
    await palette.getByRole("button", {name:"关闭"}).click();
    await p.locator(".model-summary").click();
    const models = p.getByRole("region", {name:"选择模型"});
    assert.equal(await p.locator(".option-tabs").count(),0);
    await models.getByRole("button", {name:/m1/}).click();
    await models.getByRole("button", {name:"Ultra"}).click();
    await models.getByRole("button", {name:"关闭"}).click();
    const writesBeforeCommands = state.writes.length;
    await button("技能与命令").click();
    await palette.getByRole("button", {name:/内置命令/}).click();
    await palette.getByRole("button", {name:/compact/}).click();
    await p.getByRole("dialog", {name:"内置命令"}).getByText("压缩当前对话历史，减少上下文占用。").waitFor();
    assert.equal(await p.locator(".option-tabs").count(),0);
    assert.equal(state.writes.length, writesBeforeCommands);
    await p.getByRole("dialog").getByRole("button", {name:"关闭"}).click();
    await palette.getByRole("button", {name:/技能/}).click();
    const skills = palette.locator(".palette-row");
    for (const i of [3, 1, 5, 0, 2, 4, 6, 7]) await skills.nth(i).click();
    assert(await skills.nth(8).isDisabled());
    await palette.getByRole("button", {name:"关闭"}).click();
    const input = p.getByLabel("添加文件");
    const png = await p.evaluate(
      () => document.createElement("canvas").toDataURL().split(",")[1],
    );
    const pick = async (file, reconnect = false) => {
      const chooserWait = p.waitForEvent("filechooser");
      await input.tap();
      const chooser = await chooserWait;
      assert(chooser.isMultiple());
      if (reconnect) {
        await p.evaluate(() => {
          Object.defineProperty(document, "hidden", {configurable: true, value: true});
          document.dispatchEvent(new Event("visibilitychange"));
        });
        await p.locator("[data-phase=lost]").waitFor();
        attachment = "after-picker";
        await p.evaluate(() => {
          delete document.hidden;
          document.dispatchEvent(new Event("visibilitychange"));
        });
        await ready();
      }
      await chooser.setFiles(file);
    };
    const photo = {name: "a.png", mimeType: "image/png", buffer: Buffer.from(png, "base64")};
    await pick(photo);
    await button("移除a.png").click();
    await p.waitForFunction(() => !window.urls.size);
    await pick(photo);
    await pick({name:"notes.txt", mimeType:"text/plain", buffer:Buffer.from("hello")}, true);
    await button("移除notes.txt").waitFor();
    await button("确认沿用").click();
    await p.click("#send");
    await p.locator("footer [role=alert]").waitFor();
    assert.equal(data.model, "m1");
    assert.equal(data.effort, "ultra");
    assert.deepEqual(data.skillIds, ["3", "1", "5", "0", "2", "4", "6", "7"]);
    assert.equal(data.images.length, 1);
    assert.equal(data.attachments[0].name, "notes.txt");
    assert.equal(Buffer.from(data.attachments[0].data, "base64").toString(), "hello");
    assert.equal(data.text, (await p.inputValue("#msg")).replace("@next.txt","@/demo/next.txt"));
    await go("two");
    assert.equal(await p.inputValue("#msg"), "");
    assert.equal(await p.locator(".selection button").count(), 0);
    assert(!(await p.evaluate(() => window.urls.size)));
    await p.locator(".model-summary").click();
    await p.getByText(/可预先选择下一轮/).waitFor();
    assert(await p.getByRole("region", {name:"选择模型"}).getByRole("button", {name:/m1/}).isEnabled());
    await p.keyboard.press("Escape");
    await p.getByRole("region", {name:"选择模型"}).waitFor({state:"hidden"});
    for (const height of [400, 844]) {
      await p.setViewportSize({ width: 390, height });
      assert((await p.locator("#send").boundingBox()).y + 44 <= height);
    }
    console.log(
      "图片/技能/JSON 精确边界、IME、目录竞态、技能顺序、错误留稿、跨线程隔离、URL 回收与键盘视口通过",
    );
  },
  (path, req, res, state) => {
    if (path.endsWith("capabilities"))
      return {
        assetRevision: state.revision,
        bootId: "demo",
        protocolVersion: 2,
        capabilities: { taskWrite: true, upload: true },
      };
    if (path.endsWith("skills"))
      return {
        skills: ids.map((id) => ({ name: "skill" + id, id, scope: "user" })),
      };
    if (path.endsWith("models"))
      return { models: [{ model: "m1", efforts: ["high", "ultra"] }] };
    if (path.endsWith("/release")) return {};
    if (path.endsWith("/file")) return {path:"next.txt", content:"示例文件内容"};
    if (path.endsWith("/files") || path.endsWith("/messages")) {
      let text = "";
      req.on("data", (buf) => (text += buf));
      req.on("end", () => {
        const body = JSON.parse(text);
        if (path.endsWith("/messages")) {
          data = body;
          res.writeHead(400);
          res.end();
          return;
        }
        assert.equal(body.expectedRoot, "/demo");
        if (body.directory === "/demo/dir")
          late = () =>
            res.end(
              JSON.stringify({ entries: [{ kind: "file", name: "bad.txt" }] }),
            );
        else
          res.end(
            JSON.stringify({
              entries: [
                { kind: "directory", name: "dir" },
                { kind: "file", name: "https://evil" },
                { kind: "file", name: "next.txt" },
              ],
            }),
          );
      });
      return false;
    }
    if (path.includes("/codex-tasks/")) {
      const id = path.split("/").at(-1);
      return {
        id,
        attachment: id === "one" ? attachment : id,
        cwd: "/demo",
        revision: 1,
        status: id === "two" ? "active" : "idle",
        activeTurnId: id === "two" ? "t" : null,
        lastStoredTurnId: "t",
        prompts: [],
        actions: ["send"],
        messages: [],
      };
    }
  },
);
