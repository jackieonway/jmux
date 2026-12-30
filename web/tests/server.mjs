import { chromium } from "playwright";
import { createServer } from "node:http";
import { once } from "node:events";
import fs from "node:fs";
export const dist = new URL("../dist/", import.meta.url);
export const bundle = JSON.parse(fs.readFileSync(new URL("bundle.json", dist)));
export async function run(test, api = () => undefined) {
  const state = {
    broken: false,
    revision: bundle.revision,
    writes: [],
    requests: [],
  };
  const server = createServer((req, res) => {
    const url = new URL(req.url, "http://localhost"),
      path = url.pathname === "/" ? "/index.html" : url.pathname;
    state.requests.push(req.url);
    if (req.method !== "GET") state.writes.push(path);
    if (path.endsWith("/reload")) {
      res.writeHead(204);
      return res.end();
    }
    const file = bundle.files.find((f) => f.path === path);
    res.setHeader("Cache-Control", "no-store");
    if (file) {
      if (state.broken && path === "/maskable.png") {
        res.writeHead(503);
        return res.end();
      }
      res.setHeader("Content-Type", file.mime);
      const bytes = fs.readFileSync(new URL(path.slice(1), dist));
      return res.end(
        state.broken && path === "/sw.js"
          ? bytes.toString().replace(bundle.revision, "next")
          : bytes,
      );
    }
    const value =
      api(path, req, res, state) ??
      {
        "/api/auth/status": { isAuthenticated: true, user: { id: 1 } },
        "/api/jmux/capabilities": {
          protocolVersion: 2,
          bootId: "demo",
          assetRevision: state.revision,
          capabilities: {},
        },
      }[path];
    if (res.writableEnded || value === false) return;
    res.setHeader("Content-Type", "application/json");
    if (!value) res.statusCode = 404;
    res.end(JSON.stringify(value ?? {}));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  let browser;
  try {
    browser = await chromium.launch({
      executablePath: process.env.JMUX_TEST_CHROME || chromium.executablePath(),
    });
    const base = "http://127.0.0.1:" + server.address().port;
    await test({ browser, base, state });
  } finally {
    await browser?.close();
    server.closeAllConnections();
    server.close();
  }
}


export async function openArchive(page, provider = "Codex") {
  await page.getByRole("navigation").getByRole("button", {name:"个人", exact:true}).click();
  await page.getByRole("button", {name:"已归档", exact:true}).click();
  await page.getByRole("group", {name:"归档提供方"})
    .getByRole("button", {name:provider, exact:true}).click();
}

export async function leaveArchive(page) {
  await page.locator(".account-page > header").getByRole("button", {name:"返回", exact:true}).click();
  await page.getByRole("navigation").getByRole("button", {name:"Codex", exact:true}).click();
}
