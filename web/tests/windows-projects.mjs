import assert from "node:assert/strict";
import { run, openArchive, leaveArchive } from "./server.mjs";

const api = "/api/jmux/codex-tasks";
const first = "C:\\工作 甲\\应用";
const second = "D:\\工作 乙\\应用";
const active = { id:"live", cwd:first, title:"活动甲", status:"active" };
const saved = { id:"saved", cwd:"c:/工作 甲/应用/", title:"历史甲", status:"notLoaded" };
const other = { id:"other", cwd:second, title:"历史乙", status:"notLoaded" };
const archived = { ...other, id:"archived", title:"已归档乙" };
const view = "opaque-view";
const frames = [];
const requested = [];
let online = false;
let failure = true;
let empty = false;
let denied = false;
let invalidate;

await run(async ({browser,base,state})=>{
  const page = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
  page.setDefaultTimeout(6000);
  const button = name => page.getByRole("button",{name,exact:true});
  const card = id => page.locator('.task-card[data-id="'+id+'"]');
  await page.routeWebSocket("**/ws",ws=>{
    ws.onMessage(raw=>{
      const frame = JSON.parse(raw);
      frames.push(frame);
      if (frame.threadId === "live") {
        invalidate = () => ws.send(JSON.stringify({kind:"task.turn.completed",revision:frame.revision+1,threadId:frame.threadId}));
      }
      ws.send(JSON.stringify({kind:"task.snapshot",revision:frame.revision,threadId:frame.threadId}));
    });
    ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"demo"}));
  });
  await page.goto(base+"/#/codex");
  await page.getByText("服务离线").waitFor();
  assert(!state.requests.some(url=>url.startsWith(api)));
  await button("查看独立终端").click();
  await page.getByText("独立 CLI").waitFor();
  assert(await button("新建独立 Codex 终端").isEnabled());
  await button("关闭").click();
  online=true;
  await button("刷新").click();
  await page.getByText("目录加载失败",{exact:false}).waitFor();
  await card("live").waitFor();
  assert.equal(await page.locator(".task-card:visible").count(),1);
  failure=false;
  await page.getByText("目录加载失败",{exact:false}).click();
  await page.getByText("按项目 · 未归档").waitFor();
  const projects=page.locator(".project");
  assert.equal(await projects.count(),2);
  assert.deepEqual(await page.locator(".project-name").allTextContents(),["工作 甲\\应用","工作 乙\\应用"]);
  assert.deepEqual(await page.locator(".chips button").allTextContents(),["全部 3","等待输入 0","运行中 1","就绪 2"]);
  assert.equal(await projects.first().locator(".task-card").count(),2);
  assert.equal(await card("live").count(),1);
  assert.equal(await card("live").locator(".badge").getAttribute("data-state"),"run");
  assert(state.requests.includes(api+"?cursor=live%2B1"));
  assert(state.requests.includes(api+"/catalog?cursor=saved%2B1"));
  await page.getByRole("searchbox").fill("工作 乙");
  assert.equal(await page.locator(".task-card:visible").count(),1);
  await page.getByRole("searchbox").fill("");
  await openArchive(page);
  await card("archived").waitFor();
  assert.equal(await page.locator(".task-card:visible").count(),1);
  await card("archived").click();
  await page.getByText("已归档 · 只读").waitFor();
  assert.equal(await button("恢复").count(),0);
  assert.equal(await button("删除").count(),0);
  await button("关闭").click();
  await leaveArchive(page);
  assert.deepEqual(state.writes,[]);
  await card("saved").click();
  await page.locator('[data-phase="live"]').waitFor();
  await page.getByText("历史正文",{exact:false}).waitFor();
  assert.equal(await button("打开终端").count(),0);
  assert.equal(await page.locator(".document-link,.model-summary,.goal-bar,.approval").count(),0);
  await page.locator(".older").click();
  await page.getByText("早期正文").waitFor();
  const earlier=requested.find(r=>r.url.startsWith(api+"/saved/history?"));
  assert.equal(earlier?.url,api+"/saved/history?cursor=older%2B1");
  assert.equal(earlier?.attachment,view);
  assert.equal(await page.locator(".document-link, .timeline img").count(),0);
  for(const text of ["$skill","@image","/goal","草稿保留"]){
    await page.fill("#msg",text);
    await page.waitForTimeout(180);
  }
  assert(await page.locator("#send").isDisabled());
  await page.press("#msg","Enter");
  assert.equal(await page.inputValue("#msg"),"草稿保留");
  await button("返回").click();
  await card("saved").click();
  await page.locator('[data-phase="live"]').waitFor();
  assert.equal(await page.inputValue("#msg"),"草稿保留");
  await button("返回").click();
  await card("live").click();
  await page.locator('[data-phase="live"]').waitFor();
  assert.equal(await page.locator(".goal-bar,.model-summary,.approval").count(),0);
  await page.getByText("历史正文",{exact:false}).waitFor();
  denied=true;
  invalidate();
  await page.locator('[data-phase="changed"]').waitFor();
  assert.equal(await page.getByText("历史正文",{exact:false}).count(),0);
  await button("返回").click();
  empty=true;
  await button("刷新").click();
  await page.getByText("没有匹配的任务").waitFor();
  await page.goto(base+"/#/codex-task/forbidden");
  await page.locator('[data-phase="changed"]').waitFor();
  assert(!((await page.locator("body").innerText()).includes("禁止展示")));
  assert.deepEqual(frames.map(f=>[f.type,f.threadId]),[
    ["task.subscribe","saved"],["task.subscribe","saved"],["task.subscribe","live"],
  ]);
  assert(state.writes.every(path=>[api+"/saved/release",api+"/live/release"].includes(path)));
  assert(!state.requests.some(url=>url.includes(view)));
  assert(!state.requests.some(url=>/\/(models|goal|item-image|files?|skills|commands|terminal|prompts|messages|resume|interrupt|archived)(\?|$)/.test(url)));
  assert(!state.requests.some(url=>url.startsWith("/api/jmux/sessions")));
  console.log("Windows 双游标、路径分组、只读归档、空态与重试、离线终端、历史订阅和草稿零派发通过");
},(path,req,res,state)=>{
  requested.push({url:req.url,attachment:req.headers["x-jmux-view"]});
  if (path.endsWith("/capabilities")) return {
    platform:"windows",assetRevision:state.revision,bootId:"demo",protocolVersion:2,
    providers:{codex:{available:true,kinds:["terminal"]}},
    capabilities:{contractVersion:1,taskRead:true,terminalWrite:true,codexControl:online,
      taskWrite:false,approval:false,taskTerminal:false,taskArchive:false,taskModels:false,taskGoal:false,fileRead:false},
  };
  if(path==="/api/providers/dedicated")return {sessions:[{id:"dedicated",provider:"codex",title:"独立 CLI"}]};
  const query=new URL(req.url,"http://localhost").searchParams;
  if(path===api)return empty?{tasks:[]}:query.has("cursor")?{tasks:[active]}:{tasks:[active],nextCursor:"live+1"};
  if(path===api+"/catalog"){
    if(failure){res.writeHead(503).end();return false}
    if(empty)return {tasks:[]};
    if(query.has("archived"))return query.has("cursor")?{tasks:[archived]}:{tasks:[archived],nextCursor:"archived+1"};
    return query.has("cursor")?{tasks:[saved,other]}:{tasks:[{...active,status:"notLoaded"},saved],nextCursor:"saved+1"};
  }
  const msg=text=>({type:"agentMessage",id:text,turnId:"turn",text,images:[{kind:"recorded",index:0}]});
  if(path===api+"/live" && denied){res.writeHead(403).end();return false}
  if(path===api+"/live"||path===api+"/saved"){
    const row=path.endsWith("/live")?active:saved;
    return {...row,attachment:view,revision:1,activeTurnId:null,lastStoredTurnId:"turn",
      messages:[msg("历史正文 [本地文档](./README.md) ![截图](./screenshot.png)")],
      actions:["send"],prompts:[],nextCursor:"older+1"};
  }
  if(path===api+"/saved/history")return {messages:[msg("早期正文")],nextCursor:null};
  if(path===api+"/forbidden"){res.writeHead(403).end(JSON.stringify({messages:[msg("禁止展示")]}));return false}
  if(path.endsWith("/release"))return {};
});
