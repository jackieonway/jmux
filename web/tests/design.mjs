import { createServer } from "vite";
import { chromium } from "playwright";
import assert from "node:assert/strict";
import fs from "node:fs";
import { bundle, dist } from "./server.mjs";
for (const f of bundle.files)
  assert(
    !/样张甲|swatch\.tsx|tests\/swatch/.test(
      fs.readFileSync(new URL(f.path.slice(1), dist), "utf8"),
    ),
  );
const server = await createServer({ server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  browser = await chromium.launch({
    executablePath: chromium.executablePath(),
  });
  for (const colorScheme of ["light", "dark"]) {
    const p = await browser.newPage({
      colorScheme,
      reducedMotion: "reduce",
      viewport: { width: 390, height: 844 },
    });
    p.setDefaultTimeout(4000);
    await p.goto(server.resolvedUrls.local[0] + "tests/swatch.html");
    await p.locator("h1").waitFor();
    assert.equal(
      await p
        .locator("body")
        .evaluate((el) => getComputedStyle(el).backgroundColor),
      colorScheme === "dark" ? "rgb(11, 18, 32)" : "rgb(246, 250, 251)",
    );
    await p.keyboard.press("Tab");
    assert(
      await p.evaluate(
        () =>
          document.activeElement.matches(":focus-visible") &&
          getComputedStyle(document.activeElement).outlineStyle === "solid",
      ),
    );
    assert.equal(
      await p
        .locator("button")
        .first()
        .evaluate((el) => getComputedStyle(el).transitionDuration),
      "0s",
    );
    await p.emulateMedia({ forcedColors: "active" });
    assert.equal(
      new Set(await p.locator(".badge b").allTextContents()).size,
      4,
    );
    for (const label of ["审批", "附件"]) {
      await p.getByRole("button", { name: label }).click();
      await p.locator("dialog[open]").waitFor();
      await p.keyboard.press("Escape");
      await p.locator("dialog").waitFor({ state: "detached" });
    }
    assert.deepEqual(
      await p
        .locator("h1,p,small,code,.badge,textarea")
        .evaluateAll((els) =>
          [...new Set(els.map((el) => getComputedStyle(el).fontSize))].sort(),
        ),
      ["12.5px", "12px", "13px", "15px", "20px"],
    );
    console.log(colorScheme, "样张通过");
    await p.close();
  }
} finally {
  await browser?.close();
  await server.close();
}
