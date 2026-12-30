import assert from "node:assert/strict";
import { run, openArchive, leaveArchive } from "./server.mjs";

const root = "C:\\项目 甲";
const api = "/api/jmux/codex-tasks";
const rows = ["alpha","beta"].map(id=>({id,cwd:root,title:id,status:"notLoaded"}));
const actions=[],opened=[],sessions=[{id:"plain",provider:"codex",title:"独立终端",cwd:root}];
let archived,wrong=false,failedDeletes=0;
await run(async({browser,base})=>{
  const page=await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
  page.setDefaultTimeout(5500);
  const button=name=>page.getByRole("button",{name,exact:true});
  const row=id=>page.locator(".task-swipe:visible").filter({has:page.locator('[data-id="'+id+'"]')});
  await page.routeWebSocket("**/ws",ws=>{
    ws.onMessage(raw=>{
      const f=JSON.parse(raw);
      ws.send(JSON.stringify({kind:"task.snapshot",threadId:f.threadId,revision:f.revision}));
    });
    ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"fixture"}));
  });
  await page.routeWebSocket("**/shell",ws=>ws.onMessage(raw=>{
    const f=JSON.parse(raw);
    if(f.type==="init"){
      opened.push(f.sessionId);
      ws.send(JSON.stringify({type:"ready",sessionId:f.sessionId}));
    }
    assert.notEqual(f.type,"input");
  }));
  await page.goto(base+"/#/codex");
  for(const id of ["alpha","alpha","beta"]){
    await row(id).locator(".task-card").click();
    await page.locator("[data-phase=live]").waitFor();
    await button("打开终端").evaluate(b=>{b.click();b.click()});
    await page.locator(".terminal-pane").getByText(/已连接/).waitFor();
    assert.equal(opened.at(-1),"bound-"+id);
    await button("返回").click();
    await page.locator("[data-phase=live]").waitFor();
    await button("返回").click();
  }
  assert.deepEqual(opened,["bound-alpha","bound-alpha","bound-beta"]);
  await button("打开终端").click();
  await page.getByText("独立终端",{exact:true}).waitFor();
  assert.equal(await page.locator(".terminal-choices .file").count(),1);
  await button("关闭").click();
  wrong=true;
  await row("alpha").locator(".task-card").click();
  await page.locator("[data-phase=live]").waitFor();
  await button("打开终端").click();
  await page.getByText(/无法连接当前会话/).waitFor();
  assert.equal(opened.length,3);
  await button("返回").click();
  for(const action of ["restore","delete"]){
    await row("beta").locator(".session-more").click();
    await button("归档").click();
    await row("beta").waitFor({state:"detached"});
    await openArchive(page);
    await row("beta").locator(".session-more").click();
    if(action==="restore"){
      await button("恢复").click();
    }else{
      await button("删除").click();
      await button("取消").click();
      assert.deepEqual(actions,["archive","restore","archive"]);
      await button("删除").click();
      await button("确认删除").click();
    }
    await row("beta").waitFor({state:"detached"});
    await leaveArchive(page);
  }
  assert.deepEqual(actions,["archive","restore","archive","delete"]);
  await row("alpha").waitFor();
  assert.equal(await row("beta").count(),0);
  await openArchive(page);
  for(const message of [/工作区位于 Codex 配置目录内/, /删除结果未确认/]){
    await row("blocked").locator(".session-more").click();
    await button("删除").click();
    await button("确认删除").click();
    await page.getByRole("alert").filter({hasText:message}).waitFor();
    await page.getByText(/正在更新归档/).waitFor({state:"detached"});
  }
  assert.equal(failedDeletes,2);
  console.log("Windows 同目录线程终端复用、错误绑定、独立列表和两次归档及二次确认删除通过");
},(path,req,res,state)=>{
  if(path.endsWith("/capabilities"))return {bootId:"fixture",platform:"windows",protocolVersion:2,assetRevision:state.revision,
    capabilities:{contractVersion:1,taskRead:true,codexControl:true,taskWrite:true,taskTerminal:true,terminalWrite:true,taskArchive:true}};
  if(path===api)return {tasks:[]};
  if(path===api+"/catalog")return {tasks:req.url.includes("archived=true")?(archived?[archived]:[{id:"blocked",title:"protected",cwd:root,archiveRevision:"rev-blocked"}]):rows.filter(row=>row.id!==archived?.id)};
  if(path==="/api/providers/dedicated")return {sessions};
  if(path.endsWith("/release"))return {};
  if(path.startsWith(api+"/")){
    const [,id,kind]=path.slice(api.length).split("/");
    const current=rows.find(row=>row.id===id);
    if(!kind)return {...current,attachment:"view-"+id,activeTurnId:null,lastStoredTurnId:"last-"+id,revision:0,messages:[],prompts:[],actions:[]};
    assert.equal(req.method,"POST");
    let body="";
    req.on("data",chunk=>body+=chunk);
    req.on("end",()=>{
      const v=JSON.parse(body);
      assert.equal(v.expectedRoot,root);
      assert(v.operationId);
      if(kind==="terminal"){
        assert.equal(v.attachment,"view-"+id);
        if(!sessions.some(row=>row.codexThreadId===id))sessions.push({id:"bound-"+id,codexThreadId:id,provider:"codex",cwd:root});
        res.end(JSON.stringify({id:"bound-"+id,threadId:wrong?"other":id}));
        return;
      }
      if(id==="blocked"){
        assert.equal(v.archiveRevision,"rev-blocked");
        assert.equal(v.confirmed,true);
        res.statusCode=failedDeletes++===0?409:502;
        res.end(JSON.stringify({code:failedDeletes===1?"CODEX_HOME_CONFLICT":"CODEX_FAILED"}));
        return;
      }
      assert.equal(id,"beta");
      if(kind==="commands"){
        assert.equal(v.command,"archive");
        assert.equal(v.attachment,"view-beta");
        assert.equal(v.lastStoredTurnId,"last-beta");
        archived={...current,archiveRevision:"rev-"+actions.length};
        actions.push("archive");
      }else{
        assert.equal(kind,"archived");
        assert.equal(v.archiveRevision,archived.archiveRevision);
        assert.equal(v.confirmed,v.action==="delete");
        actions.push(v.action);
        if(v.action==="delete")rows.splice(rows.indexOf(current),1);
        archived=undefined;
      }
      res.end('{"ok":true}');
    });
    return false;
  }
});
