import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { join } from "node:path";
import { run } from "./server.mjs";

const preview = process.env.JMUX_PREVIEW_DIR;
const hosts = {a: "dev-linux", b: "studio"};
const example = [
  {id:"request",turnId:"previous",role:"user",text:"检查一下手机上搜索栏被键盘遮挡的问题，保留当前筛选条件。"},
  {id:"response",turnId:"previous",role:"assistant",text:[
    "已在窄屏复现。键盘打开后，搜索栏仍按原窗口高度定位。",
    "### 调整方案",
    "1. 根据可视区域重新计算布局。\n2. 保留搜索词和筛选条件。\n3. 切回竖屏后恢复滚动位置。",
    "建议先检查 **输入和切屏** 两个场景，再运行移动端用例。",
  ].join("\n\n")},
];

const root = "/api/jmux/codex-remote";
const thread = "shared-id";
const calls = [],
  ids = new Set(),
  errors = [];
let canWrite = true,
  approval = true,
  writable = true,
  remote = true,
  auth = true,
  mode = "",
  finish,
  resume;
const choice = {
  token: "opaque-approval",
  kind: "approval",
  description: "npm run test:mobile\n验证搜索栏布局和筛选状态。",
  choices: ["decline", "cancel"],
};
const questions = {
  token: "opaque-questions",
  kind: "questions",
  questions: [
    {
      id: "choice",
      question: "选择颜色",
      options: [{ label: "蓝" }, { label: "绿" }],
      isOther: true,
    },
    {
      id: "multi",
      question: "选择内容",
      multiSelect: true,
      options: [{ label: "摘要" }, { label: "明细" }, { label: "附录" }],
    },
    { id: "text", question: "说明" },
  ],
};
const snapshot = (workspace) => ({
  attachment: "hidden-" + workspace,
  revision: 1,
  status: "idle",
  activeTurnId: null,
  lastStoredTurnId: "previous",
  canSend: true,
  canInterrupt: false,
  prompts: [],
  messages: workspace==="a" ? [...example] : [{role:"assistant",text:"另一台主机的会话"}],
  hasMore: false,
});
let view = snapshot("a");
const button = (page, name) => page.getByRole("button", { name, exact: true });
const activity = (action) => calls.filter((call) => call.action === action);
const wait = async (test) => {
  for (let i = 0; i < 200 && !test(); i++)
    await new Promise((resolve) => setTimeout(resolve, 10));
  assert(test());
};
await run(
  async ({ browser, base, state }) => {
    const p = await browser.newPage({
      locale: "zh-CN",
      viewport: { width: 320, height: 740 },
      hasTouch: true,
    });
    p.setDefaultTimeout(7500);
    const shot=async name=>{
      if(!preview)return;
      await mkdir(preview,{recursive:true});
      await p.setViewportSize({width:393,height:852});
      await p.evaluate(async()=>{await document.fonts.ready; document.activeElement?.blur();});
      await p.screenshot({path:join(preview,"remote-"+name+".png"), animations:"disabled"});
      await p.setViewportSize({width:320,height:740});
    };
    await p.clock.install();
    p.on("pageerror", (e) => errors.push(e.name));
    const detail = p.locator(".remote-detail");
    const back = button(p, "返回会话列表");
    const attach = button(p, "重新接入"),
      exit = button(p, "退出控制"),
      refresh = button(p, "刷新");
    const editor = p.getByLabel("消息", { exact: true });
    const open = async (id) => {
      // 两台主机上的同名工作区和同 ID 线程不能共享控制视图。
      const host = hosts[id];
      const project = p.locator(".project.remote-project").filter({
        has: p
          .locator(".project-toggle .project-host")
          .filter({ hasText: host }),
      });
      const toggle = project.locator(".project-toggle");
      await toggle.waitFor();
      if ((await toggle.getAttribute("aria-expanded")) !== "true")
        await toggle.click();
      await project.locator(".task-card").click();
      await detail.waitFor();
      assert.equal(await button(p,"接入控制").count(),0);
      assert(
        (await p.locator(".scope-label .project-host").innerText()).includes(
          host,
        ),
      );
    };
    const go = async () => {
      await p.goto(base + "/?case=" + state.requests.length + "#/codex");
      await p.locator(".remote-project .project-toggle").first().waitFor();
      assert.equal(
        await p.locator(".project-source, .remote-project .task-card").count(),
        0,
      );
      await open("a");
    };
    const idle = async () => p.waitForFunction(
      () => document.querySelector(".remote-control header button[aria-label='刷新']")?.disabled === false,
    );
    const reload = async () => {
      const next = p.waitForResponse((r) => r.url().endsWith("/control"));
      await refresh.click();
      await next;
      await idle();
    };
    const hidden = async (value) =>
      p.evaluate((h) => {
        Object.defineProperty(document, "hidden", {
          configurable: true,
          value: h,
        });
        document.dispatchEvent(new Event("visibilitychange"));
      }, value);
    const nextPoll = async () => {
      const n = activity("refresh").length;
      await p.clock.fastForward(4100);
      await wait(() => activity("refresh").length > n);
    };
    // 帐号和逐个工作区同时显式授权，任何一项关闭均不发送接入请求。
    for ([canWrite, writable] of [
      [false, true],
      [true, false],
      [true, "true"],
      [true, undefined],
    ]) {
      await go();
      await detail.getByText("远程会话 · 只读").waitFor();
      await detail.locator(".timeline .mine").waitFor();
      await detail.locator(".reply .markdown h3").waitFor();
      assert.equal(await attach.count(), 0);
      assert.equal(await editor.count(), 0);
      if(!canWrite)await shot("01-readonly");
    }
    assert.equal(calls.length,0);
    writable = true;
    const readRequests=state.requests.filter(r=>r===root+"/a/"+thread).length;
    await go();
    await editor.waitFor();
    assert.equal(activity("attach").length,1);
    assert.equal(state.requests.filter(r=>r===root+"/a/"+thread).length,readRequests);
    assert.equal(await detail.locator(".card,.remote-attach").count(),0);
    assert(await p.locator(".frame > nav").isHidden());
    await detail.locator(".mine").waitFor();
    await detail.locator(".reply .markdown strong").waitFor();
    await detail.locator(".composer textarea").waitFor();
    await button(p,"展开输入框").click();
    assert.equal(await button(p,"收起输入框").getAttribute("aria-pressed"),"true");
    await button(p,"收起输入框").click();
    await editor.fill("移动端换行");
    await editor.press("Enter");
    assert.equal(await editor.inputValue(),"移动端换行\n");
    assert.equal(activity("send").length,0);
    await editor.fill("");
    await shot("02-conversation");
    await nextPoll();
    await idle();
    await hidden(true);
    const pause = calls.length;
    await p.clock.fastForward(20000);
    assert.equal(calls.length, pause);
    await hidden(false);
    await wait(() => calls.length > pause);
    await idle();
    mode = "slow";
    await nextPoll();
    await wait(() => !!resume);
    await editor.fill("先验证竖屏，再检查横屏。");
    assert(await editor.isEditable());
    assert(await button(p, "发送").isDisabled());
    mode = "";
    resume();
    await idle();
    await button(p, "发送").evaluate((b) => {
      b.click();
      b.click();
    });
    await button(p, "追加").waitFor();
    assert.equal(activity("send").length, 1);
    assert.equal(activity("send")[0].text, "先验证竖屏，再检查横屏。");
    assert.equal(await editor.inputValue(), "");
    await editor.fill("也检查一下切回竖屏后的状态。");
    await detail.locator(".running").waitFor();
    await shot("03-running");
    await button(p, "追加").click();
    await p.getByText("已追加", { exact: true }).waitFor();
    assert.equal(activity("send")[1].expectedTurnId, "turn");
    p.once("dialog", (dialog) => dialog.dismiss());
    await button(p, "停止").click();
    assert.equal(activity("interrupt").length, 0);
    p.once("dialog", (dialog) => dialog.accept());
    await button(p, "停止").click();
    await button(p, "发送").waitFor();
    assert.equal(activity("interrupt").length, 1);

    view.prompts = [choice];
    view.canSend = false;
    view.revision++;
    await reload();
    const panel=p.getByRole("dialog",{name:"审批与提问"});
    await panel.getByText("等待审批",{exact:true}).waitFor();
    await shot("04-approval");
    await button(panel,"关闭").click();
    await p.locator(".pending").click();
    await panel.waitFor();
    assert.equal(await button(p, "同意").count(), 0);
    await button(p, "拒绝").evaluate((b) => {
      b.click();
      b.click();
    });
    await p.getByText("选择颜色", { exact: true }).waitFor();
    assert.equal(activity("answer").length, 1);
    assert.equal(activity("answer")[0].answer, "decline");
    assert.equal(activity("answer")[0].token, choice.token);
    await p.getByLabel("蓝").check();
    await p.getByLabel("摘要").check();
    await p.getByLabel("明细").check();
    assert(await button(p, "提交回答").isDisabled());
    await p.getByLabel("说明", { exact: true }).fill("确认");
    mode = "stale";
    await nextPoll();
    await panel.getByText(/状态未同步/).waitFor();
    assert(await button(panel, "提交回答").isDisabled());
    mode = "";
    await button(panel, "核对状态").click();
    await idle();
    assert.equal(await p.getByLabel("说明", { exact: true }).inputValue(), "确认");
    await button(p, "提交回答").click();
    await p.getByText("已答复", { exact: true }).waitFor();
    assert.equal(activity("answer")[1].token, questions.token);
    assert.deepEqual(activity("answer")[1].answer, {
      choice: "蓝",
      multi: ["摘要", "明细"],
      text: "确认",
    });
    assert(
      await p
        .locator(".screen.codex")
        .evaluate((el) => el.scrollWidth <= el.clientWidth),
    );

    // 新快照保持阅读位置，有新增内容时由用户决定是否回到底部。
    const timeline = detail.locator("main.timeline");
    view.messages=Array.from({length:30},(_,i)=>({id:"row-"+i,turnId:"turn",role:"assistant",text:"记录 "+i}));
    await reload();
    await timeline.getByText("记录 29",{exact:true}).waitFor();
    await p.waitForFunction(()=>{const el=document.querySelector(".timeline");return el.scrollHeight>el.clientHeight && el.scrollHeight-el.clientHeight-el.scrollTop<3;});
    await timeline.evaluate(el=>{el.scrollTop=0;el.dispatchEvent(new Event("scroll"));});
    view.messages.push({role:"assistant",text:"最后一条",id:"row-30",turnId:"turn"});
    await reload();
    await detail.locator(".latest").waitFor();
    assert(await timeline.evaluate(el=>el.scrollTop<5));
    await detail.locator(".latest").click();
    await p.waitForFunction(()=>{const el=document.querySelector(".timeline");return el.scrollHeight-el.clientHeight-el.scrollTop<3;});
    await editor.fill("轮次变化前的草稿");
    view.lastStoredTurnId="new-turn";
    view.revision++;
    await reload();
    await button(p,"确认沿用").waitFor();
    assert(await button(p,"发送").isDisabled());
    await button(p,"确认沿用").click();
    mode = "unknown";
    await editor.fill("待核对");
    await button(p, "发送").click();
    await p.getByText(/操作结果未知/).waitFor();
    const uncertain = calls.length;
    await p.clock.fastForward(15000);
    assert.equal(calls.length, uncertain);
    assert(await button(p, "发送").isDisabled());
    assert.equal(await editor.inputValue(), "待核对");
    mode = "";
    await reload();
    assert(await button(p, "发送").isEnabled());
    assert.equal(await editor.inputValue(), "待核对");
    assert.equal(activity("send").length, 3);
    mode = "stale";
    await refresh.click();
    await p.getByText(/状态未同步/).waitFor();
    assert(await button(p, "发送").isDisabled());
    mode = "";
    await reload();
    await back.click();
    view = snapshot("b");
    await open("b");
    await wait(() => activity("release").length === 1);
    assert.equal(activity("release")[0].attachment, "hidden-a");
    await editor.waitFor();
    await detail.getByText("另一台主机的会话").waitFor();
    assert.equal(await editor.inputValue(), "");
    await exit.click();
    await attach.waitFor();
    await wait(() => activity("release").length === 2);
    assert.equal(activity("release")[1].attachment, "hidden-b");
    // 接入未完成即切换，也只释放对应的服务端视图。
    mode = "late";
    await attach.click();
    await wait(() => !!finish);
    await back.click();
    mode="";
    view=snapshot("a");
    await open("a");
    await editor.waitFor();
    finish();
    await wait(() => activity("release").length === 3);
    assert.equal(activity("release")[2].attachment,"hidden-b");
    assert.equal(await detail.getByText("另一台主机的会话").count(),0);
    await exit.click();
    await attach.waitFor();
    mode = "";
    approval = false;
    view = { ...snapshot("a"), prompts: [choice] };
    await go();
    await editor.waitFor();
    await p.getByText("请在原端处理。").waitFor();
    assert.equal(await button(p, "拒绝").count(), 0);
    assert.equal(activity("answer").length, 2);
    mode = "version";
    await refresh.click();
    await p.getByText(/页面版本已变化/).waitFor();
    assert.equal(await editor.count(), 0);
    await exit.click();
    await attach.waitFor();
    mode = "denied";
    await attach.click();
    await p.getByText(/控制权限或会话已失效/).waitFor();
    assert.equal(await editor.count(), 0);
    await exit.click();
    await attach.waitFor();
    mode = "revoked";
    await attach.click();
    await p.locator(".gate").waitFor();
    assert(
      !state.requests.some(
        (url) => url.includes("hidden-") || url.includes("opaque-"),
      ),
    );
    assert(
      state.writes.every((url) =>
        [
          root + "/a/" + thread + "/control",
          root + "/b/" + thread + "/control",
        ].includes(url),
      ),
    );
    assert(
      !state.requests.some((url) => url.startsWith("/api/jmux/codex-tasks/")),
    );
    assert.deepEqual(errors, []);
    console.log(
      "远程只读、自动接入、Markdown、滚动与手机草稿、追加、中断、审批、单选多选与文字、可见刷新、未知锁定、旧快照、释放、权限、版本和撤销通过",
    );
  },
  (url, req, res, state) => {
    if (url === "/api/auth/status")
      return { isAuthenticated: auth, user: auth ? { id: 1 } : null };
    if (url.endsWith("/capabilities"))
      return {
        assetRevision: state.revision,
        platform: "windows",
        bootId: "boot",
        protocolVersion: 2,
        capabilities: {
          contractVersion: 1,
          taskRead: true,
          codexControl: false,
          remoteCodex: remote,
          taskWrite: canWrite,
          approval,
        },
      };
    if (url === root)
      return {
        workspaces: ["a", "b"].map((id) => ({
          id,
          host: hosts[id],
          hostKey: "host-" + id,
          label: "atlas-web",
          available: true,
          writable,
        })),
      };
    if (!url.startsWith(root + "/")) return;
    const [work, target, kind] = url.slice(root.length + 1).split("/");
    if (work === "summary") {
      assert(target === "a" || target === "b");
      assert.equal(req.method, "GET");
      return {
        projects: [{
          id: target,
          threads: [
            { id: thread, title: "修复移动端搜索栏遮挡", status: "idle", updatedAt: 100 },
          ],
          hasMore: false,
        }],
      };
    }
    assert.equal(target, thread);
    if (!kind)
      return {
        messages: example,
        hasMore: false,
      };
    assert.equal(kind, "control");
    assert.equal(req.method, "POST");
    assert.equal(req.headers["x-jmux-boot"], "boot");
    assert.equal(req.headers["x-jmux-assets"], state.revision);
    assert.equal(req.headers["x-jmux-protocol"], "2");
    assert.equal(req.headers["content-type"], "application/json");
    let raw = "";
    req.on("data", (b) => (raw += b));
    req.on("end", () => {
      const body = JSON.parse(raw);
      const reply = (data, code = 200) =>
        res
          .writeHead(code, { "content-type": "application/json" })
          .end(JSON.stringify(data));
      const { action, operationId } = body;
      assert.match(operationId, /^[0-9a-f-]{36}$/);
      assert(!ids.has(operationId));
      ids.add(operationId);
      calls.push(body);
      if (action === "release") {
        assert.deepEqual(body, {
          action,
          operationId,
          attachment: "hidden-" + work,
        });
        return reply({ ok: true });
      }
      assert(canWrite && writable === true);
      if (mode === "revoked") {
        auth = false;
        return reply({}, 401);
      }
      if (mode === "denied") return reply({ code: "CONTROL_DISABLED" }, 403);
      if (mode === "version") return reply({ code: "CLIENT_STALE" }, 409);
      if (action === "attach") {
        assert.deepEqual(body, { action, operationId });
        if (mode === "late") {
          const old = { ...view };
          finish = () => reply(old);
          return;
        }
        return reply(view);
      }
      assert.equal(body.attachment, view.attachment);
      if (action === "refresh") {
        assert.deepEqual(body, {
          action,
          operationId,
          attachment: view.attachment,
        });
        if (mode === "slow") {
          resume = () => reply(view);
          return;
        }
        return reply(mode === "stale" ? { ...view, revision: 0 } : view);
      }
      assert.equal(body.revision, view.revision);
      assert.equal(body.expectedTurnId, view.activeTurnId);
      assert.equal(body.lastStoredTurnId, view.lastStoredTurnId);
      if (mode === "unknown") return reply({ code: "OUTCOME_UNKNOWN" }, 502);
      view.revision++;
      if (action === "send") {
        view.messages.push({role:"user",text:body.text},{
          role: "assistant",
          text: view.activeTurnId ? "已追加" : "正在检查竖屏输入，随后会测试横屏切换。",
        });
        Object.assign(view, {
          status: "active",
          activeTurnId: "turn",
          lastStoredTurnId: "turn",
          canInterrupt: true,
        });
      } else if (action === "interrupt") {
        Object.assign(view, {
          status: "idle",
          activeTurnId: null,
          canInterrupt: false,
        });
      } else if (action === "answer") {
        assert(approval);
        assert.equal(body.token, view.prompts[0].token);
        if (body.token === choice.token) view.prompts = [questions];
        else {
          view.prompts = [];
          view.canSend = true;
          view.messages.push({ role: "assistant", text: "已答复" });
        }
      } else assert.fail(action);
      reply({ ok: true });
    });
    return false;
  },
);
