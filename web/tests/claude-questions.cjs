// Real Claude Code TUI, isolated account and local Messages API.
const fs = require("node:fs"),
  http = require("node:http"),
  assert = require("node:assert/strict");
module.exports = async ({ home, env, listen, until }) => {
  const cli = require("node:child_process")
    .execFileSync("which", ["claude"])
    .toString()
    .trim();
  let step = 0;
  const models = [],
    answers = [];
  const port = await listen(
    http.createServer(async (req, res) => {
      let raw = "";
      for await (const chunk of req) raw += chunk;
      if (!req.url.startsWith("/v1/messages")) return res.writeHead(404).end();
      const body = JSON.parse(raw);
      if (!body.stream) {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(
          JSON.stringify({
            id: "msg_validation",
            role: "assistant",
            type: "message",
            model: body.model,
            content: [{ type: "text", text: "ok" }],
            stop_reason: "end_turn",
            usage: { input_tokens: 10, output_tokens: 1 },
          }),
        );
        return;
      }
      const last = body.messages.findLast((m) => m.role === "user");
      if (!body.tools?.some((t) => t.name === "AskUserQuestion"))
        return require("../../tests/claude-response.cjs")(res, body);
      if (
        last.content.some?.((c) => c.type === "tool_result") &&
        !JSON.stringify(last).includes("fixture-ask")
      ) {
        answers.push(JSON.stringify(last));
        return require("../../tests/claude-response.cjs")(
          res,
          body,
          "answer received",
        );
      }
      if (!JSON.stringify(last).includes("fixture-ask" + (step + 1)))
        return require("../../tests/claude-response.cjs")(res, body);
      models.push(body.model);
      step++;
      const input = {
        questions: [
          {
            header: "Color",
            question: "Which color?",
            multiSelect: step === 2,
            options: [
              { label: "Blue", description: "Blue sky" },
              { label: "Green", description: "Green tree" },
            ],
          },
        ],
      };
      if (step === 3)
        input.questions.push({
          header: "Count",
          question: "How many?",
          multiSelect: false,
          options: [
            { label: "One", description: "First" },
            { label: "Two", description: "Second" },
          ],
        });
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      const event = (type, data) =>
        res.write(
          `event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`,
        );
      event("message_start", {
        message: {
          id: "msg_ask" + step,
          type: "message",
          role: "assistant",
          model: body.model,
          content: [],
          usage: { input_tokens: 10, output_tokens: 1 },
          stop_reason: null,
        },
      });
      event("content_block_start", {
        index: 0,
        content_block: {
          type: "tool_use",
          id: "toolu_" + step,
          name: "AskUserQuestion",
          input: {},
        },
      });
      event("content_block_delta", {
        index: 0,
        delta: {
          type: "input_json_delta",
          partial_json: JSON.stringify(input),
        },
      });
      event("content_block_stop", { index: 0 });
      event("message_delta", {
        delta: { stop_reason: "tool_use" },
        usage: { output_tokens: 1 },
      });
      event("message_stop", {});
      res.end();
    }),
  );
  fs.mkdirSync(home + "/.claude/skills/initial-demo", {recursive:true});
  fs.writeFileSync(home + "/.claude/skills/initial-demo/SKILL.md", "---\nname: initial-demo\ndescription: Test initial input\n---\nshort test");
  fs.writeFileSync(home + "/initial-example.txt","example");
  fs.writeFileSync(
    home + "/.claude/settings.json",
    JSON.stringify({
      model: "sonnet",
      env: {
        ANTHROPIC_DEFAULT_HAIKU_MODEL: "gateway-small",
        ANTHROPIC_DEFAULT_SONNET_MODEL: "gateway-standard",
        ANTHROPIC_DEFAULT_OPUS_MODEL: "gateway-large",
      },
    }),
  );
  fs.writeFileSync(
    home + "/.claude.json",
    JSON.stringify({
      hasCompletedOnboarding: true,
      projects: { [home]: { hasTrustDialogAccepted: true } },
    }),
  );
  Object.assign(env, {
    ANTHROPIC_AUTH_TOKEN: "fixture-only",
    ANTHROPIC_BASE_URL: "http://127.0.0.1:" + port,
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
    DISABLE_AUTOUPDATER: "1",
  });
  fs.writeFileSync(
    home + "/claude",
    `#!/bin/sh
export PATH=/usr/bin:/bin
exec '${cli}' --strict-mcp-config --tools AskUserQuestion "$@"
`,
    { mode: 0o700 },
  );
  return async (page) => {
    const btn = (name) => page.getByRole("button", { name, exact: true });
    page.setDefaultTimeout(12000);
    try {
      await page.goto(new URL("/#/new", page.url()).href);
      await page.getByRole("button", { name: /Claude/ }).click();
      await page.getByLabel("名称").fill("提问测试");
      await btn("选择目录").click();
      await page.getByLabel("目录路径").fill(home);
      await btn("使用此目录").click();
      const prompt=page.getByLabel("初始提示");
      for (const prefix of ["$","/"]) {
        await prompt.fill(prefix+"initial");
        await page.getByRole("option",{name:/initial-demo/}).click();
        assert.equal(await prompt.inputValue(),"/initial-demo ");
      }
      await prompt.fill("@initial-example");
      await page.getByRole("option",{name:/initial-example.txt/}).click();
      assert.equal(await prompt.inputValue(),"@"+home+"/initial-example.txt ");
      await prompt.fill("");
      await page.locator(".launch select").first().selectOption("haiku");
      await btn("创建专用会话").click();
      await btn("确认创建").click();
      const ask = async (n) => {
        await page.getByLabel("消息", { exact: true }).fill("fixture-ask" + n);
        await btn("发送").click();
        await page.getByRole("dialog", { name: "Claude 提问" }).waitFor();
      };
      await ask(1);
      assert.equal(models[0], "gateway-small");
      const custom = "自己输入中文".repeat(9);
      await page.getByLabel("其他回答").fill(custom);
      await btn("提交回答").click();
      await until(() => answers.length === 1);
      assert(answers[0].includes(custom));
      console.log("首轮模型及中文自定义回答通过");
      await page.locator(".model-summary").click();
      await page
        .locator(".model-picker-list button")
        .filter({ has: page.getByText("gateway-large", { exact: true }) })
        .first()
        .click();
      await page
        .locator(".prompt-choices button")
        .filter({ hasText: /Yes, switch/ })
        .click();
      await page
        .locator(".model-summary")
        .filter({ hasText: "gateway-large" })
        .waitFor();
      await ask(2);
      assert.equal(models[1], "gateway-large");
      assert.equal(await page.getByText(/模型已从/).count(),0);
      await page.getByRole("checkbox").first().check();
      await page.getByLabel("其他回答").fill("还有文字");
      await btn("提交回答").click();
      await until(() => answers.length === 2);
      assert(answers[1].includes("Blue") && answers[1].includes("还有文字"));
      console.log("实时模型切换及下一条模型请求、多选附加文字通过");
      await ask(3);
      await page.getByRole("radio").last().check();
      await btn("提交回答").click();
      await page.getByText("How many?", { exact: true }).waitFor();
      await page.getByLabel("其他回答").fill("另外三个");
      await btn("提交回答").click();
      await page
        .locator(".prompt-choices button")
        .filter({ hasText: "Submit answers" })
        .click();
      await until(() => answers.length === 3);
      assert(answers[2].includes("Green") && answers[2].includes("另外三个"));
      console.log("多题切换及最终确认通过");
    } catch (e) {
      console.log(
        "夹具",
        models,
        answers,
        (await page.locator("body").innerText()).slice(-600),
        (await page.locator(".chat-terminal-screen").allTextContents())
          .join("")
          .slice(-500),
      );
      throw e;
    }
  };
};
