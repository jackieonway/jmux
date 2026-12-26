// Isolated real app-server + local Responses fixture + real JMux + Chromium WebAuthn.
const { chromium } = require("playwright");
const { spawn, execFileSync } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs"),
  path = require("node:path"),
  os = require("node:os");
const http = require("node:http"),
  https = require("node:https"),
  net = require("node:net");
const wait = require("node:timers/promises").setTimeout;
const assert = require("node:assert/strict");
const home = fs.mkdtempSync(path.join(os.tmpdir(), "jmux-gate-"));
const control = path.join(
  home,
  ".codex/app-server-control/app-server-control.sock",
);
fs.mkdirSync(path.dirname(control), { recursive: true });
const env = {
  HOME: home,
  CODEX_HOME: path.join(home, ".codex"),
  PATH: process.env.PATH,
  LANG: "C.UTF-8",
  HTTP_PROXY: "http://127.0.0.1:1",
  HTTPS_PROXY: "http://127.0.0.1:1",
  NO_PROXY: "localhost,127.0.0.1",
  TMUX_TMPDIR: home,
};
const bin = path.resolve(
  process.env.JMUX_TEST_BIN || path.join(__dirname, "../../target/debug/jmux"),
);
const opts = { cwd: home, env, stdio: ["ignore", "pipe", "pipe"] };
const children = [],
  servers = [],
  streams = new Set();
function start(binary, args) {
  const child = spawn(binary, args, opts);
  children.push(child);
  return child;
}
function track(s) {
  streams.add(s);
  s.on("close", () => streams.delete(s));
  s.on("error", () => s.destroy());
  return s;
}
async function listen(s, address = 0) {
  servers.push(s);
  s.on("connection", track);
  s.listen(address, "127.0.0.1");
  await once(s, "listening");
  return s.address().port;
}
async function free() {
  const s = net.createServer();
  const port = await listen(s);
  s.close();
  await once(s, "close");
  return port;
}
async function until(f) {
  for (let i = 0; i < 100; i++) {
    if (await f()) return;
    await wait(60);
  }
  throw Error("等待测试条件超时");
}
// Dedicated PTY brokers deliberately outlive the HTTP server. In this isolated
// fixture only, stop brokers and descendants belonging to this exact test HOME.
function cleanupFixtureBrokers() {
  const processes = new Map();
  for (const entry of fs.readdirSync('/proc')) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      const root = '/proc/' + entry;
      const args = fs.readFileSync(root + '/cmdline').toString().split('\0');
      const vars = fs.readFileSync(root + '/environ').toString().split('\0');
      const status = fs.readFileSync(root + '/status', 'utf8');
      if (!vars.includes('HOME=' + home)) continue;
      const parent = Number(status.match(/^PPid:\s*(\d+)/m)?.[1]);
      processes.set(Number(entry), {args, parent});
    } catch {}
  }
  const roots = new Set([...processes].filter(([,p]) => p.args[0] === bin && p.args[1] === '--pty-agent').map(([pid]) => pid));
  const found = new Set(roots);
  let changed = true;
  while (changed) {
    changed = false;
    for (const [pid, p] of processes) if (found.has(p.parent) && !found.has(pid)) { found.add(pid); changed = true; }
  }
  for (const pid of [...found].sort((a,b) => b-a)) { try { process.kill(pid, 'SIGTERM'); } catch {} }
}
let browser;
const restartPty = process.argv.includes("--pty-restart");
const unit = restartPty && process.argv.includes("--systemd")
  ? path.basename(home) + ".service" : null;
async function main() {
  const mirrors = process.argv.includes("--mirrors")
    ? require("./mirrors.cjs")({home,opts,until}) : null;
  const shared = process.argv.includes("--shared")
    ? await require("./dual.cjs")({
        home,
        control,
        opts,
        listen,
        track,
        start,
        until,
      })
    : null;
  const claudeChat = process.argv.includes("--claude-questions")
    ? await require("./claude-questions.cjs")({ home, env, listen, until })
    : process.argv.includes("--claude-chat")
    ? await require("./claude-chat.cjs")({ home, env, listen, until })
    : null;
  const claude = process.argv.includes("--claude")
    ? await require("./claude.cjs")({ home, env, listen, until })
    : null;
  const rollback = process.argv.includes("--rollback");
  const settings = rollback || process.argv.includes("--settings");
  const pty = process.argv.includes("--pty")
    ? require("./pty.cjs")(home, until)
    : null;
  const port = await free();
  execFileSync(
    "openssl",
    [
      "req",
      "-x509",
      "-newkey",
      "rsa:2048",
      "-nodes",
      "-keyout",
      "key",
      "-out",
      "cert",
      "-days",
      "1",
      "-subj",
      "/CN=jmux.test",
      "-addext",
      "subjectAltName=DNS:jmux.test",
    ],
    opts,
  );
  const proxy = https.createServer(
    {
      cert: fs.readFileSync(path.join(home, "cert")),
      key: fs.readFileSync(path.join(home, "key")),
    },
    (req, res) => {
      const up = http.request(
        {
          host: "127.0.0.1",
          port,
          method: req.method,
          path: req.url,
          headers: { ...req.headers, "x-forwarded-proto": "https" },
        },
        (r) => {
          if (shared?.drop && req.url.endsWith("/messages")) {
            if (r.statusCode === 204) shared.accepted = true;
            r.resume();
            res.destroy();
            return;
          }
          res.writeHead(r.statusCode, r.headers);
          r.pipe(res);
        },
      );
      up.on("error", () => res.destroy());
      req.pipe(up);
    },
  );
  proxy.on("upgrade", (req, socket, head) => {
    const up = track(
      net.connect(port, "127.0.0.1", () => {
        up.write(
          `GET ${req.url} HTTP/1.1\r\n` +
            Object.entries(req.headers)
              .map(([k, v]) => `${k}: ${v}\r\n`)
              .join("") +
            "X-Forwarded-Proto: https\r\n\r\n",
        );
        up.write(head);
        socket.pipe(up).pipe(socket);
      }),
    );
    socket.on("close", () => up.destroy());
    socket.on("error", () => up.destroy());
  });
  const origin = "https://jmux.test:" + (await listen(proxy));
  Object.assign(env, {
    PUBLIC_ORIGIN: origin,
    RP_ID: "jmux.test",
    ...(shared
      ? { JMUX_TASK_WRITE: "1", JMUX_UPLOAD: "1", JMUX_APPROVAL: "1", JMUX_TERMINAL_WRITE: "1" }
      : pty || restartPty || claude || claudeChat
        ? { JMUX_TERMINAL_WRITE: "1", ...(claudeChat ? { JMUX_UPLOAD: "1" } : {}) }
        : settings
          ? { JMUX_PREFERENCES: "1" }
          : { JMUX_READ_ONLY: "1" }),
    SERVER_PORT: String(port),
  });
  const code = execFileSync(bin, ["pair"], opts)
    .toString()
    .match(/Pairing code: (\S+)/)[1];
  // Simulate a systemd PATH that cannot resolve the fixture CLI without JMux.
  if (claudeChat) {
    env.PATH = path.join(home, 'no-cli-here');
    env.JMUX_DISCOVERED_CLI_PATH = path.join(home, 'old-cli');
    env.JMUX_CLI_PATH = home;
  } else env.PATH = home;
  if (unit) {
    execFileSync("systemd-run", [
      "--user", "--quiet", "--collect", "--unit=" + unit,
      "--working-directory=" + home, "/usr/bin/env", "-i",
      "XDG_RUNTIME_DIR=" + process.env.XDG_RUNTIME_DIR,
      ...Object.entries(env).map(([key, value]) => key + "=" + value),
      bin, "start",
    ]);
  }
  const service = unit ? null : start(bin, ["start"]);
  let serviceLeak = false;
  for (const stream of service ? [service.stdout, service.stderr] : []) {
    let tail = "";
    stream.on("data", (chunk) => {
      const text = tail + chunk;
      if (text.includes(code)) serviceLeak = true;
      tail = text.slice(-code.length);
    });
  }
  await until(() =>
    fetch("http://127.0.0.1:" + port + "/health")
      .then((r) => r.ok)
      .catch(() => false),
  );
  browser = await chromium.launch({
    executablePath: chromium.executablePath(),
    args: [
      // 配对页比较整帧字节，避免局部重绘在输入框外留下不同的边缘像素。
      "--disable-partial-raster",
      "--host-resolver-rules=MAP jmux.test 127.0.0.1",
      "--no-proxy-server",
      "--ignore-certificate-errors-spki-list=" +
        require("node:crypto")
          .createHash("sha256")
          .update(
            new (require("node:crypto").X509Certificate)(
              fs.readFileSync(path.join(home, "cert")),
            ).publicKey.export({ format: "der", type: "spki" }),
          )
          .digest("base64"),
    ],
  });
  const context = await browser.newContext({
    ignoreHTTPSErrors: true,
    locale: "zh-CN",
    viewport: { width: 390, height: 844 },
  });
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  let leaked = false,
    closed = false,
    opened = false;
  const check = (s) => {
    if (s.includes(code)) leaked = true;
  };
  page.on("console", (msg) => check(msg.text()));
  page.on("pageerror", (e) => check(e.message));
  page.on("request", (req) => {
    check(req.url().split("#")[0]);
    if (
      req.postData()?.includes(code) &&
      !(
        req.method() === "POST" &&
        req.url().startsWith(origin + "/api/auth/passkey/register/")
      )
    )
      leaked = true;
  });
  page.on("websocket", (ws) => {
    ws.on("framereceived", () => (opened = true));
    ws.on("close", () => (closed = true));
  });
  await page.goto(origin + "/#/pair?code=" + encodeURIComponent(code));
  await page.locator("#pair-code").waitFor();
  check(page.url());
  check(JSON.stringify(await cdp.send("Page.getNavigationHistory")));
  assert((await page.inputValue("#pair-code")) === code);
  assert.equal(
    await page.locator("#pair-code").getAttribute("type"),
    "password",
  );
  await page.locator("#pair-code").focus();
  await page.locator("h1").click();
  await page.waitForTimeout(200);
  await page.evaluate(() => document.fonts.ready);
  const masked = () => page.screenshot({animations:"disabled",caret:"hide"});
  const shot = await masked();
  await page.fill("#pair-code", "a".repeat(code.length));
  await page.locator("h1").click();
  await page.waitForTimeout(200);
  assert(shot.equals(await masked()));
  await page.fill("#pair-code", code);
  await page.click("#pair-go");
  await page.locator("nav").waitFor();
  await until(() => opened);
  console.log("首次配对与 WSS 建连通过");
  await page.waitForFunction(() => !!navigator.serviceWorker.controller);
  check(
    await page.evaluate(async () => {
      let s = JSON.stringify([localStorage, sessionStorage]);
      for (const k of await caches.keys()) {
        const cache = await caches.open(k);
        for (const r of await cache.keys()) {
          if (new URL(r.url).pathname.startsWith("/api/")) throw Error();
          s += r.url + (await (await cache.match(r)).text());
        }
      }
      return s;
    }),
  );
  assert(!leaked);
  if (mirrors) return mirrors(page);
  if (shared) return shared(page);
  if (restartPty) {
    return require("./pty-restart.cjs")({
      page, home, until, unit,
      async restart() {
        if (unit) execFileSync("systemctl", ["--user", "restart", unit]);
        else {
          service.kill("SIGKILL");
          await once(service, "exit");
          start(bin, ["start"]);
        }
        await until(() =>
          fetch("http://127.0.0.1:" + port + "/health")
            .then((r) => r.ok)
            .catch(() => false),
        );
      },
    });
  }
  if (pty) return pty(page);
  if (claudeChat) return claudeChat(page);
  if (claude) return claude(page);
  if (rollback)
    return require("./rollback.cjs")({
      page,
      context,
      bin,
      start,
      service,
      port,
      until,
    });
  if (settings)
    return require("./devices.cjs")({
      page,
      browser,
      origin,
      until,
      home,
      pair: () =>
        execFileSync(bin, ["pair"], opts)
          .toString()
          .match(/Pairing code: (\S+)/)[1],
    });
  await context.clearCookies();
  await page.reload();
  await page.locator("#pair-go").waitFor();
  await page.getByRole("button", { name: "配对设备" }).click();
  await page.fill("#pair-code", code);
  await page.click("#pair-go");
  await page.locator("[role=alert]").waitFor();
  console.log("已使用码拒绝");
  const extra = execFileSync(bin, ["pair"], opts)
    .toString()
    .match(/Pairing code: (\S+)/)[1];
  execFileSync(
    "/usr/bin/python3",
    [
      "-c",
      `import sqlite3;db=sqlite3.connect('.jmux/jmux.db');db.execute('UPDATE pairing_tokens SET expires_at=1 WHERE used=0');db.commit()`,
    ],
    opts,
  );
  await page.fill("#pair-code", extra);
  await page.click("#pair-go");
  await page.waitForFunction(
    () =>
      document.querySelector("#pair-code").value === "" &&
      document.querySelector("[role=alert]"),
  );
  console.log("过期拒绝");
  await page.getByRole("button", { name: "通行密钥", exact: true }).click();
  await page.evaluate(() => {
    navigator.credentials.get = async () => {
      throw new DOMException("", "NotAllowedError");
    };
  });
  await page.click("#pair-go");
  await page.getByText(/已取消/).waitFor();
  await page.reload();
  opened = false;
  await page.click("#pair-go");
  await page.locator("nav").waitFor();
  await until(() => opened);
  closed = false;
  const result = await page.evaluate(async () => {
    const r = await fetch("/api/auth/devices");
    const { devices } = await r.json();
    return (
      await fetch("/api/auth/devices/" + encodeURIComponent(devices[0].id), {
        method: "DELETE",
      })
    ).status;
  });
  assert.equal(result, 200);
  await until(() => closed);
  await page.locator("#pair-code").waitFor();
  assert.equal(await page.locator("nav").count(), 0);
  assert(!leaked);
  console.log("模拟取消、已有设备登录、真实撤销断流与私有视图清空通过");
  await page.addInitScript(() => delete window.PublicKeyCredential);
  await page.reload();
  await page.getByText(/系统浏览器/).waitFor();
  assert(await page.isDisabled("#pair-go"));
  assert(!serviceLeak);
  if (process.env.JMUX_REVIEW)
    await page.screenshot({
      path: path.join(process.env.JMUX_REVIEW, "U01-no-passkey.png"),
    });
  console.log("无 WebAuthn 明确引导且无绕过");
}
main()
  .catch((e) => {
    console.error(
      e.name, e.message,
      e.stack?.match(
        /(?:gate|dual|input-real|pty|devices|claude(?:-chat)?|rollback).cjs:\d+/g,
      ),
    );
    process.exitCode = 1;
  })
  .finally(async () => {
    await browser?.close();
    for (const s of streams) s.destroy();
    for (const s of servers) s.close();
    for (const child of children)
      if (child.exitCode === null && child.signalCode === null) {
        child.kill();
        await once(child, "exit");
      }
    if (unit) {
      try { execFileSync("systemctl", ["--user", "stop", unit]); } catch {}
    }
    cleanupFixtureBrokers();
    fs.rmSync(home, { recursive: true });
  });
