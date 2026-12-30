import assert from "node:assert/strict";
import { run } from "./server.mjs";
const root = "C:\\work", project = root + "\\项目 甲";
const sessions = [], posts = [], frames = [], unsupported = [];
let available = "claude", unknown = false, revoked = false;
await run(async ({browser,base}) => {
  const page = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844},hasTouch:true});
  page.setDefaultTimeout(6000);
  await page.routeWebSocket("**/shell", ws => {
    ws.onMessage(message => {
      const frame = JSON.parse(message);
      frames.push(frame);
      if (frame.type === "init") {
        assert.equal(frame.shellProtocolVersion,2);
        ws.send(JSON.stringify({type:"ready",sessionId:frame.sessionId}));
      }
    });
  });
  const button = name => page.getByRole("button",{name,exact:true});
  for (const cli of ["claude","codex"]) {
    available = cli;
    await page.goto(base + "/#/list");
    await page.reload();
    await button("新建").click();
    const missing = page.getByRole("button",{name:cli==="claude"?/Codex/:/Claude/});
    assert(await missing.isDisabled());
    await page.getByLabel("名称").fill("test-"+cli);
    await page.getByLabel("初始提示").fill("测试 & 引号");
    if (cli === "claude") {
      // Codex 未安装且没有模型目录时，Claude 仍可使用 CLI 支持的强度。
      await page.getByLabel("思考强度").selectOption("high");
    } else {
      assert.equal(await page.getByLabel("思考强度").count(),0);
    }
    await button("选择目录").click();
    await button("C:\\").click();
    await button(root).click();
    await button("项目 甲").click();
    await button("使用此目录").click();
    if (cli === "claude") {
      for (const [code, label] of [
        ["CLI_NOT_FOUND", /主机未找到所选 CLI/],
        ["PTY_START_FAILED", /终端启动失败/],
        ["PTY_STARTUP_EXIT", /CLI 在启动时退出/],
      ]) {
        await page.route("**/api/providers/dedicated", r => r.fulfill({status:503,json:{code}}), {times:1});
        await button("创建专用会话").click();
        await button("确认创建").click();
        await page.getByRole("alert").filter({hasText:label}).waitFor();
        assert.equal(await page.getByLabel("名称").inputValue(), "test-claude");
        assert.equal(await page.getByLabel("初始提示").inputValue(),"测试 & 引号");
      }
    }
    await page.getByLabel("权限").selectOption("full");
    await button("创建专用会话").click();
    await page.getByText(/工作区外/).waitFor();
    const before=posts.length;
    await button("确认创建").evaluate(b=>{b.click();b.click()});
    await button("断开").waitFor();
    assert.equal(posts.length,before+1);
    const post = posts.at(-1);
    assert.equal(post.cwd,project);
    assert.equal(post.directoryId,"selected");
    assert.equal(post.cli,cli);
    assert.equal(post.effort,cli === "claude" ? "high" : "");
    assert.equal(post.kind,"terminal");
    assert.equal(post.fullAccess,true);
    assert(page.url().endsWith("#/dedicated/"+cli+"/terminal"));
    await page.setViewportSize({width:844,height:390});
    await page.reload();
    await button("断开").click();
    await button("连接").click();
    await button("断开").waitFor();
    await page.setViewportSize({width:390,height:844});
    await page.goto(base+"/#/list");
    await page.locator(".terminal-session").filter({hasText:"test-"+cli}).locator(".enter").click();
    await button("断开").waitFor();
    assert(page.url().endsWith("#/dedicated/"+cli+"/terminal"));
    await page.locator(".terminal-pane").getByText(/已连接/).waitFor();
    assert(frames.filter(v=>v.type==="init"&&v.sessionId===cli).length>=4);
  }
  await page.goto(base+"/#/list");
  await page.locator("nav").waitFor();
  assert.deepEqual(await page.locator("nav button").allTextContents(),["终端","Codex","状态","个人"]);
  await page.locator("nav").getByText("Codex",{exact:true}).click();
  const codex=page.locator(".screen.codex");
  await codex.locator(".terminal-session").first().waitFor();
  assert.equal(await codex.locator(".terminal-session").count(),1);
  assert((await codex.innerText()).includes("test-codex"));
  await codex.getByText("新建",{exact:true}).click();
  await page.getByText("新建独立 Codex 终端").waitFor();
  assert.equal(await page.locator(".providers").count(),0);
  await page.goto(base+"/#/status");
  await page.getByText("系统 · Windows x64").waitFor();
  await page.getByText("终端容量",{exact:true}).waitFor();
  await page.getByText("2 / 16",{exact:true}).waitFor();
  assert.equal(await page.getByText("配额窗口",{exact:true}).count(),0);
  unknown=true;
  await page.goto(base+"/#/new");
  await page.getByLabel("名称").fill("unknown");
  await button("选择目录").click();
  await button("C:\\").click();
  await button(root).click();
  await button("使用此目录").click();
  await button("创建专用会话").click();
  await button("确认创建").click();
  await button("查看终端列表").click();
  await page.locator(".terminal-session").first().waitFor();
  assert.equal(posts.length,3);
  assert.equal(posts.at(-1).directoryId,"root");
  assert.equal(frames.filter(v=>v.type==="input").length,0);
  revoked=true;
  await page.evaluate(()=>window.dispatchEvent(new Event("jmux:revoked")));
  await page.locator(".gate").waitFor();
  assert.deepEqual(unsupported,[]);
  console.log("Windows 模拟通过，覆盖双入口、中文路径、缺失 CLI、双击、刷新与断线、结果未知及撤销");
},(path,req,res,state)=>{
  if(path==="/api/auth/status")return {isAuthenticated:!revoked,user:{id:1}};
  if(path==="/api/jmux/capabilities")return {
    protocolVersion:2,bootId:"test",assetRevision:state.revision,platform:"windows",
    capabilities:{terminalWrite:true,tmuxDiscovery:false,claudeChat:false,terminalRecovery:false},
    providers:Object.fromEntries(["claude","codex"].map(cli=>[cli,{available:cli===available,kinds:cli===available?["terminal"]:[]}]))
  };
  if(path==="/api/jmux/status")return {generatedAt:Date.now(),system:{environment:"Windows x64",uptimeSeconds:3600,cpu:{usagePercent:13},memory:{totalBytes:1024,usedBytes:256,usedPercent:25},disks:[{id:"D:",usedPercent:42}]},terminals:{active:2,limit:16,codex:true,claude:false}};
  if(path==="/api/jmux/claude/models")return {models:[]};
  if(path==="/api/providers/fs/dir-suggestions"){
    const params=new URL(req.url,"http://localhost").searchParams;
    assert(!params.has("scope"));
    const top=["~",root].includes(params.get("prefix"));
    return {data:{home:root,current:top?root:project,parent:top?null:root,exact:true,
      directoryId:top?"root":"selected",suggestions:top?[project]:[],entries:top?[{name:"项目 甲",path:project}]:[]}};
  }
  if(path==="/api/providers/dedicated"){
    if(req.method==="GET")return {sessions,limit:16,active:sessions.length};
    let bytes="";
    req.on("data",chunk=>bytes+=chunk);
    req.on("end",()=>{
      const body=JSON.parse(bytes);
      posts.push(body);
      if(unknown){res.writeHead(504);res.end();return;}
      const session={id:body.cli,provider:body.cli,title:body.name,cwd:body.cwd,dedicated:true};
      sessions.push(session);
      res.writeHead(201,{"content-type":"application/json"});
      res.end(JSON.stringify({data:{...session,kind:"terminal"}}));
    });
    return false;
  }
  if(path.startsWith("/api/"))unsupported.push(path);
});
