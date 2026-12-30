import assert from "node:assert/strict";
import { run, openArchive } from "./server.mjs";

const rows = [
  {id:"a",provider:"claude",title:"已核验",claudeSessionId:"a"},
  {id:"b",provider:"claude",title:"未绑定"},
  {id:"c",provider:"claude",title:"离线快照",archiveOnly:true,archived:true},
];
const writes = [], streams = [];
await run(async({browser,base,state})=>{
  const page = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
  page.setDefaultTimeout(6000);
  const connected = Promise.withResolvers();
  await page.routeWebSocket("**/shell", ws => ws.onMessage(msg=>{
    const frame=JSON.parse(msg);
    streams.push(frame);
    if(frame.type==="init")connected.resolve();
    if(frame.type==="init")ws.send(JSON.stringify({type:"ready",sessionId:frame.sessionId}));
  }));
  const btn = name=>page.getByRole("button",{name,exact:true});
  const card = title=>page.locator(".terminal-session:visible").filter({hasText:title});
  const more = title=>card(title).locator(".session-more").click();
  await page.goto(base+"/#/list");
  await card("已核验").locator(".enter").click();
  await page.getByText("合成记录二").waitFor();
  await btn("更早消息").click();
  await page.getByText("合成记录一").waitFor();
  assert.equal(await btn("发送").count(),0);
  assert.equal(streams.length,0);
  await btn("返回").click();
  await card("未绑定").locator(".enter").click();
  await btn("断开").waitFor();
  await Promise.race([connected.promise, new Promise((_,reject)=>setTimeout(()=>reject(Error("init")),5000).unref())]);
  assert.equal(streams.filter(x=>x.type==="init"&&x.sessionId==="b").length,1);
  assert(!state.requests.some(x=>x.includes("b/history")));
  await btn("返回").click();
  await more("已核验");
  await btn("归档").click();
  await openArchive(page, "Claude");
  await more("已核验");
  await btn("恢复").click();
  await more("离线快照");
  await page.getByText(/已离线/).waitFor();
  await btn("删除归档记录").click();
  await btn("取消").click();
  assert.equal(writes.length,2);
  await btn("删除归档记录").click();
  await btn("确认删除").click();
  await page.getByText("没有匹配的已归档终端").waitFor();
  assert.deepEqual(writes.map(x=>[x.id,x.archived,x.delete]),[["a",true,false],["a",false,false],["c",false,true]]);
  assert(!streams.some(x=>x.type==="input"));
  console.log("Claude 只读历史、分页、未绑定回退、离线快照、恢复和二次确认通过");
},(path,req,res,state)=>{
  if(path==="/api/jmux/capabilities") return {platform:"windows",bootId:"fixture",assetRevision:state.revision,protocolVersion:2,
    capabilities:{contractVersion:1,terminalWrite:true,preferences:true,claudeChat:false,claudeHistory:true}};
  if(path==="/api/providers/dedicated")return {sessions:rows,active:2,limit:16};
  if(path==="/api/providers/dedicated/a/history"){
    const older = req.url.includes("before=second");
    return {session:{id:"a",provider:"claude",title:"已核验"},hasMore:!older,cursorLost:false,
      messages:[{role:"user",kind:"text",id:older?"first":"second",content:older?"合成记录一":"合成记录二"}]};
  }
  if(path==="/api/jmux/claude/archive"){
    let raw="";
    req.on("data",chunk=>raw+=chunk);
    req.on("end",()=>{
      const change=JSON.parse(raw);writes.push(change);
      const index=rows.findIndex(r=>r.id===change.id);
      if(change.delete)rows.splice(index,1);else rows[index].archived=change.archived;
      res.writeHead(200,{"content-type":"application/json"});res.end(JSON.stringify({archived:change.archived}));
    });
    return false;
  }
});
