import assert from "node:assert/strict";
import { run, openArchive } from "./server.mjs";

const source = {
  source:"windows", id:"source", provider:"claude", title:"本地镜像", status:"running",
  projectPath:"D:\\工作区", generation:{pid:1,startedAtMs:2,epoch:"first"},
  transcriptAvailable:false,transcript:"unavailable",
};
const frames=[],changes=[];
let present=false;
await run(async({browser,base,state})=>{
  const page=await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
  page.setDefaultTimeout(5000);
  await page.routeWebSocket("**/shell", ws=>ws.onMessage(raw=>{
    const f=JSON.parse(raw);
    frames.push(f);
    if(f.type==="init"){
      ws.send(JSON.stringify({type:"ready",sessionId:f.sessionId,shellProtocolVersion:1}));
      ws.send(JSON.stringify({type:"output",data:"只读测试"}));
    }
  }));
  const button=name=>page.getByRole("button",{name,exact:true});
  const mirror=page.locator(".terminal-session:visible").filter({hasText:source.title});
  await page.goto(base+"/#/list");
  await page.getByText("没有匹配的终端").waitFor();
  present=true;
  await button("刷新").click();
  await mirror.waitFor();
  const kind=page.getByLabel("终端类型");
  await kind.selectOption("dedicated");
  assert.equal(await mirror.count(),0);
  await kind.selectOption("session");
  await mirror.locator(".enter").click();
  await button("复制").waitFor();
  assert.deepEqual(frames,[{type:"init",mode:"mirror",sessionId:source.id,generation:source.generation,
    shellProtocolVersion:1,bootId:"boot",assetRevision:state.revision}]);
  for (const name of ["发送","改名","结束","同意"]) assert.equal(await button(name).count(),0);
  await page.setViewportSize({width:844,height:390});
  await page.keyboard.type("bad");
  await page.reload();
  await button("复制").waitFor();
  assert.equal(frames.length,2);
  assert.deepEqual(frames[0],frames[1]);
  await button("返回").click();
  await mirror.locator(".session-more").click();
  await button("归档").click();
  await openArchive(page, "Claude");
  await mirror.waitFor();
  assert.deepEqual(changes,[{kind:"session",id:source.id,generation:source.generation,archived:true,delete:false}]);
  assert(!state.requests.some(path=>path.includes("providers/dedicated")));
  assert.deepEqual(state.writes,["/api/jmux/claude/archive"]);
  console.log("Windows 显式只读源的发现、筛选、刷新、接入、归档和无输入帧通过");
},(path,req,res,state)=>{
  if(path==="/api/jmux/capabilities")return {platform:"windows",protocolVersion:2,bootId:"boot",
    assetRevision:state.revision,capabilities:{contractVersion:1,mirrorRead:true,tmuxDiscovery:false,terminalWrite:false,preferences:true}};
  if(path==="/api/jmux/sessions")return {discovery:"ok",sessions:present?[source]:[]};
  if(path==="/api/jmux/sessions/source/detail")return {session:source,messages:[],cursorLost:false,hasMore:false};
  if(path==="/api/jmux/claude/archive"){
    let data="";
    req.on("data",bytes=>data+=bytes);
    req.on("end",()=>{
      changes.push(JSON.parse(data));source.archived=true;
      res.writeHead(200,{"content-type":"application/json"});
      res.end('{"archived":true}');
    });
    return false;
  }
});
