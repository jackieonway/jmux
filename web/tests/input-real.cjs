const assert = require("node:assert/strict"),
  fs = require("node:fs");
module.exports = async ({
  page,
  post,
  events,
  live,
  until,
  skill,
  home,
  read,
  writes,
}) => {
  const kinds = [];
  page.on("request", (req) => {
    if (req.url().endsWith("/messages")) {
      const body = req.postDataJSON();
      kinds.push([
        body.skillIds?.length ?? 0,
        !!body.text,
        body.images?.length ?? 0,
      ]);
    }
  });
  const button = (name) => page.getByRole("button", { name, exact: true });
  await button("文件").click();
  await button("input.txt").waitFor();
  assert.equal(await page.getByText("outside-link").count(), 0);
  await button("input.txt").click();
  await page.locator("dialog").waitFor({ state: "hidden" });
  assert.equal(await page.inputValue("#msg"), "@input.txt ");
  await page.fill("#msg", "");
  const waitRound = async (n) => {
    await until(
      () => events.filter((e) => e.method === "turn/completed").length === n,
    );
    await live();
    await until(async () => (await read()).data[0].status === "completed");
  };
  const png = await page.evaluate(
    () => document.createElement("canvas").toDataURL().split(",")[1],
  );
  await page
    .locator("input[type=file]")
    .setInputFiles({
      name: "one.png",
      mimeType: "image/png",
      buffer: Buffer.from(png, "base64"),
    });
  await post("#send", "messages");
  await waitRound(3);
  await page.waitForFunction(
    () => document.querySelector(".timeline img")?.naturalWidth === 300,
  );
  assert.equal(fs.readdirSync(home + "/.jmux/uploads").length, 1);
  console.log("纯图真实提交与历史授权回显通过");
  await button("模型与技能").click();
  const chosen = page.getByRole("checkbox", { name: /local-example/ });
  await chosen.check();
  await page.waitForFunction(
    () => document.querySelector("select").options.length > 1,
  );
  await button("关闭").click();
  await page.locator("dialog").waitFor({ state: "hidden" });
  fs.renameSync(skill, home + "/removed");
  await page.fill("#msg", "retained");
  const [r] = await Promise.all([
    page.waitForResponse((r) => r.url().endsWith("/messages")),
    page.click("#send"),
  ]);
  assert.equal(r.status(), 400);
  await page.locator("footer [role=alert]").waitFor();
  assert.equal(await page.inputValue("#msg"), "retained");
  fs.renameSync(home + "/removed", skill);
  await page.fill("#msg", "");
  await post("#send", "messages");
  await waitRound(4);
  assert.deepEqual(kinds, [
    [0, false, 1],
    [1, true, 0],
    [1, false, 0],
  ]);
  assert.equal(writes.length, 4);
  console.log(
    "真实技能失效留稿及恢复后纯技能发送通过，外端确认文本→图→技能三轮",
  );
};
