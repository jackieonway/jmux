import assert from "node:assert/strict";
import { run } from "./server.mjs";

const cwd = "D:\\工作区 甲";
const roots = [{id:"root",path:cwd}];
const baseApi = "/api/jmux/codex-tasks";
const posts = [], initial = [], mutations = [], frames = [], sessions = [];
const skills = Array.from({length:9},(_,i)=>({id:"skill-"+i,name:"工具"+i,scope:"project"}));
const models = [{model:"auto",default:true,efforts:["medium"]},{model:"custom",efforts:["high","low"]}];
let online=true, authenticated=true, staleCreate=false, staleSend=false;
let current="saved", turn=null, revision=1, socket;
const modelWarning=/模型或强度已失效/;

await run(async({browser,base,state})=>{
  const page=await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
  page.setDefaultTimeout(6000);
  const button=name=>page.getByRole("button",{name,exact:true});
  const choose=async()=>{
    await button("选择目录").click();
    await button("D:\\").click();
    await button(cwd).click();
    await button("使用此目录").click();
  };
  const task=button("创建 Codex 任务");
  const terminal=button("创建专用会话");
  const prompt=page.getByLabel("初始提示");
  const live=()=>page.locator('[data-phase="live"]').waitFor();
  const confirm=async action=>{
    await action.click();
    await button("确认创建").evaluate(b=>{b.click();b.click()});
  };
  await page.routeWebSocket("**/ws",ws=>{
    socket=ws;
    ws.onMessage(raw=>{
      const f=JSON.parse(raw);
      frames.push(f);
      assert.equal(f.type,"task.subscribe");
      ws.send(JSON.stringify({kind:"task.snapshot",threadId:f.threadId,revision:f.revision}));
    });
    ws.send(JSON.stringify({type:"server_hello",bootId:"boot",protocolVersion:2}));
  });
  await page.routeWebSocket("**/shell",ws=>ws.onMessage(raw=>{
    const f=JSON.parse(raw);
    frames.push(f);
    if(f.type==="init")ws.send(JSON.stringify({type:"ready",sessionId:f.sessionId}));
  }));

  // 显式空白任务不发送消息，也不建立独立终端。
  await page.goto(base+"/#/codex");
  await button("新建 Codex 任务").click();
  await choose();
  await confirm(task);
  await live();
  assert.equal(posts.length,1);
  assert.equal(posts[0].kind,"codex");
  assert.equal(posts[0].prompt,"");
  assert.equal(posts[0].cwd,cwd);
  assert.equal(posts[0].rootId,"root");
  assert.equal(posts[0].directoryId,"chosen");
  assert.equal(mutations.length,0);
  assert.equal(frames.filter(f=>f.type==="init").length,0);

  await page.goto(base+"/#/new");
  await choose();
  await prompt.fill("/review");
  assert(await task.isDisabled());
  assert.equal(await page.getByRole("option",{name:"/review"}).count(),0);
  await prompt.fill("@not-a-file");
  await page.waitForTimeout(220);
  for (let i=0;i<skills.length;i++) {
    const text=skills.slice(0,i).map(s=>"$"+s.name+" ").join("");
    await prompt.fill(text+"$"+skills[i].name);
    await page.getByRole("option",{name:skills[i].name,exact:true}).click();
    if(i===8)await page.getByText(/最多选择 8 项技能/).waitFor();
  }
  assert(initial.length>=9);
  for(const body of initial) assert.deepEqual(body,{cli:"codex",expectedRoot:cwd,rootId:"root",directoryId:"chosen"});
  const draft=skills.slice(0,8).map(s=>"$"+s.name+" ").join("")+"启动任务";
  await prompt.fill(draft);
  await page.getByLabel(/^模型/).selectOption("custom");
  await page.getByLabel("思考强度").selectOption("high");
  staleCreate=true;
  await confirm(task);
  await page.getByText(modelWarning).waitFor();
  assert.equal(await prompt.inputValue(),draft);
  assert(await task.isDisabled());
  assert.equal(posts.length,2);
  assert.equal(posts[1].model,"custom");
  assert.equal(posts[1].effort,"high");
  assert.deepEqual(posts[1].skillIds,skills.slice(0,8).map(s=>s.id));
  await button("使用默认模型").click();
  staleCreate=false;
  await confirm(task);
  await live();
  assert.equal(posts.length,3);
  assert.equal(posts[2].prompt,draft);
  assert.equal(posts[2].kind,"codex");
  assert.equal(posts[2].model,"");
  assert.equal(mutations.length,0);

  // 离线任务入口仍可明确选择独立终端，并将提示原样交给 CLI。
  online=false;
  await page.goto(base+"/#/new");
  await page.reload();
  await button("新建独立 Codex 终端").click();
  await choose();
  await prompt.fill("/goal 仅作 CLI 初始提示");
  await confirm(terminal);
  await page.locator(".terminal-pane").getByText(/已连接/).waitFor();
  assert.equal(posts.length,4);
  assert.equal(posts[3].kind,"terminal");
  assert.equal(posts[3].prompt,"/goal 仅作 CLI 初始提示");
  assert(!("skillIds" in posts[3]));
  assert.equal(frames.filter(f=>f.type==="init").length,1);

  online=true;
  await page.goto(base+"/#/codex-task/saved");
  await page.reload();
  await live();
  assert.equal(await button("打开终端").count(),0);
  assert.equal(await button("文件").count(),0);
  await button("技能").click();
  await page.getByText("/工具0",{exact:true}).waitFor();
  assert.equal(await page.getByText("内置命令",{exact:false}).count(),0);
  await button("关闭").click();
  await page.fill("#msg","@not-a-file");
  await page.waitForTimeout(220);
  await page.fill("#msg","/goal 继续");
  assert(await page.locator("#send").isDisabled());
  await page.press("#msg","Enter");
  assert.equal(mutations.length,0);
  await page.fill("#msg","恢复这条已保存会话");
  await page.locator(".model-summary").click();
  await page.locator(".model-picker-list button").filter({hasText:"custom"}).click();
  await button("高").click();
  await button("关闭").click();
  staleSend=true;
  await page.click("#send");
  await page.getByText(modelWarning).waitFor();
  assert.equal(await page.inputValue("#msg"),"恢复这条已保存会话");
  assert(await page.locator("#send").isDisabled());
  assert.equal(mutations.length,1);
  assert.equal(mutations[0].model,"custom");
  assert.equal(mutations[0].effort,"high");
  await button("沿用当前模型").click();
  staleSend=false;
  await page.locator("#send").evaluate(b=>{b.click();b.click()});
  await page.waitForFunction(()=>!document.querySelector("#msg").value);
  assert.equal(mutations.length,2);
  assert.equal(mutations[1].url,baseApi+"/saved/messages");
  assert.equal(mutations[1].expectedTurnId,null);
  assert.equal(mutations[1].lastStoredTurnId,"saved-turn");
  assert.equal(mutations[1].attachment,"view-saved");
  assert.equal(mutations[1].text,"恢复这条已保存会话");
  turn="running-turn";
  socket.send(JSON.stringify({kind:"task.turn.started",threadId:"saved",revision:++revision}));
  await page.locator("#interrupt").waitFor();
  await page.fill("#msg","追问");
  await page.click("#send");
  await page.waitForFunction(()=>!document.querySelector("#msg").value);
  assert.equal(mutations[2].expectedTurnId,turn);
  assert.equal(mutations[2].lastStoredTurnId,turn);
  page.once("dialog",dialog=>dialog.accept());
  await page.click("#interrupt");
  await page.getByText(/请求停止/).waitFor();
  assert.equal(mutations[3].url,baseApi+"/saved/interrupt");
  assert.equal(mutations[3].expectedTurnId,turn);
  await page.fill("#msg","旧视图草稿");
  turn=null;
  socket.send(JSON.stringify({kind:"task.turn.completed",threadId:"saved",revision:++revision}));
  await button("确认沿用").waitFor();
  assert(await page.locator("#send").isDisabled());
  await page.press("#msg","Enter");
  authenticated=false;
  await page.evaluate(()=>window.dispatchEvent(new Event("jmux:revoked")));
  await page.locator(".gate").waitFor();
  assert.equal(mutations.length,4);
  const ids=[...posts,...mutations].map(x=>x.operationId);
  assert(ids.every(Boolean));
  assert.equal(new Set(ids).size,ids.length);
  assert(!state.requests.some(path=>/\/(files?|commands|goal|terminal|prompts)(\?|$)/.test(path)));
  console.log("Codex 空白任务、显式终端、八技能、模型失效、历史首发、追问、中断、撤销及能力隔离通过");
},(path,req,res,state)=>{
  if(path==="/api/auth/status")return {isAuthenticated:authenticated,user:{id:1}};
  if(path.endsWith("/capabilities"))return {
    platform:"windows",bootId:"boot",assetRevision:state.revision,protocolVersion:2,
    providers:{codex:{available:true,kinds:["terminal","codex"]}},
    capabilities:{contractVersion:1,taskRead:true,taskWrite:true,taskModels:true,codexControl:online,terminalWrite:true,
      fileRead:false,taskArchive:false,taskGoal:false,taskTerminal:false,approval:false},
  };
  if(path==="/api/providers/fs/dir-suggestions")return {data:{home:cwd,roots,rootId:"root",current:cwd,
    suggestions:[],directoryId:"chosen",entries:[]}};
  if(path.endsWith("/models"))return {models};
  if(path===baseApi||path===baseApi+"/catalog")return {tasks:[]};
  if(path.endsWith("/release"))return {};
  if(path==="/api/providers/dedicated"&&req.method==="GET")return {sessions};
  if(req.method==="POST"){
    let raw="";
    req.on("data",chunk=>raw+=chunk);
    req.on("end",()=>{
      const body=JSON.parse(raw);
      assert.equal(req.headers["x-jmux-boot"],"boot");
      assert.equal(req.headers["x-jmux-assets"],state.revision);
      if(path==="/api/providers/initial/skills"){
        initial.push(body);
        res.end(JSON.stringify({skills}));
      }else if(path==="/api/providers/dedicated"){
        posts.push(body);
        if(staleCreate){res.writeHead(409).end('{"code":"MODEL_UNAVAILABLE"}');return}
        current="task-"+posts.length;
        const data={id:current,kind:body.kind,provider:"codex",title:body.name,cwd};
        if(body.kind==="terminal")sessions.push(data);
        res.writeHead(201).end(JSON.stringify({data}));
      }else{
        mutations.push({...body,url:path});
        if(staleSend)res.writeHead(409).end('{"code":"MODEL_UNAVAILABLE"}');
        else res.writeHead(204).end();
      }
    });
    return false;
  }
  if(path.endsWith("/skills"))return {skills};
  if(path.startsWith(baseApi+"/")){
    const id=path.split("/").at(-1);
    return {id,attachment:"view-"+id,revision,activeTurnId:turn,cwd,actions:["send"],prompts:[],messages:[],
      status:turn?"active":id==="saved"?"notLoaded":"idle",lastStoredTurnId:turn||"saved-turn"};
  }
});
