import assert from "node:assert/strict";
import fs from "node:fs";
import { run } from "./server.mjs";

const models = process.env.JMUX_TEST_CATALOG
  ? JSON.parse(fs.readFileSync(process.env.JMUX_TEST_CATALOG)).models
  : Array.from({ length: 82 }, (_, i) => ({
      value: "provider-" + i,
      displayName: "Gateway model " + i,
    }));
const last = models.at(-1);
await run(
  async ({ browser, base }) => {
    const page = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 390, height: 844 },
      hasTouch: true,
    });
    page.setDefaultTimeout(6500);
    page.on("pageerror", (e) => console.log(e.message));
    await page.routeWebSocket("**/*", (ws) =>
      ws.send(
        JSON.stringify({
          type: "server_hello",
          protocolVersion: 2,
          bootId: "demo",
        }),
      ),
    );
    await page.goto(base + "/#/new");
    await page.getByRole("button", { name: /Claude/ }).click();
    const options = page
      .locator("select")
      .filter({ has: page.locator('option[value="' + last.value + '"]') });
    await options.waitFor();
    assert.equal(await options.locator("option").count(), models.length + 1);
    await options.selectOption(last.value);
    assert.equal(await options.inputValue(), last.value);
    assert.equal(
      await options.locator("option:checked").textContent(),
      last.displayName,
    );
    await page.goto(base + "/#/dedicated/one");
    await page.locator(".model-summary").click();
    const rows = page.locator(".model-picker-list button");
    await rows.last().waitFor();
    assert.equal(await rows.count(), models.length);
    const query = page.getByRole("searchbox");
    await query.fill(last.displayName);
    assert(
      (await rows.locator("strong").allTextContents()).includes(
        last.displayName,
      ),
    );
    await query.fill(last.value);
    assert(
      (await rows.locator("strong").allTextContents()).includes(
        last.displayName,
      ),
    );
    console.log(
      "Claude 新建及会话内模型选择、显示名与 ID 搜索通过",
      models.length,
    );
  },
  (path, req, res, state) => {
    if (path.endsWith("capabilities"))
      return {
        protocolVersion: 2,
        assetRevision: state.revision,
        bootId: "demo",
        capabilities: { terminalWrite: true },
      };
    if (path.endsWith("/claude/models")) return { models };
    if (path.endsWith("/providers/dedicated"))
      return {
        sessions: [{ id: "one", provider: "claude", claudeSessionId: "one" }],
      };
    if (path.endsWith("/history"))
      return {
        session: {
          id: "one",
          title: "test",
          provider: "claude",
          cwd: "/tmp",
          model: models[0].value,
        },
        messages: [],
      };
    return undefined;
  },
);
