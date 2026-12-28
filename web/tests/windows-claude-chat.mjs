// 专用会话的屏幕/回执夹具。真实 ConPTY 另见 claude_binding_contract。
import assert from "node:assert/strict";
import {run} from "./server.mjs";
const id="fixture-claude", basePath="/api/providers/dedicated/"+id;
const row={id,claudeSessionId:id,provider:"claude",title:"专用 Claude",cwd:"C:\\测试 甲"};
const detail={session:{...row,model:"sonnet"},messages:[],cursorLost:false,hasMore:false};
const frames=[], entered=[], goals=[];
let active,connections=0,screen="ready",focus=0,checked=false,paste="",mutation=false;
const until=async test=>{
  for(let i=0;i<150;i++){if(await test())return;await new Promise(r=>setTimeout(r,40));}
  throw Error("等待回执超时，当前屏幕 "+screen);
};
function paint(next=screen) {
  if(next!==screen){screen=next;focus=0;checked=false;}
  const mark=i=>focus===i?"❯ ":"  ";
  let lines=["❯  ","? for shortcuts"];
  if(screen.startsWith("approval"))lines=[screen,mark(0)+"1. Yes",mark(1)+"2. No","Enter to confirm · Esc to cancel"];
  if(screen==="one"||screen==="many"){
    const check=screen==="many"?"[ ] ":"";
    lines=["Ask · Submit",screen,mark(0)+"1. "+(checked?"[x] ":check)+"Red",mark(1)+"2. "+check+"Blue",mark(2)+"3. "+check+"Other"];
    if(check)lines.push(mark(3)+"Submit");
    lines.push("↑ ↓ to navigate · Esc to cancel");
  }
  active.send(Buffer.from("\x1b[2J\x1b["+(25-lines.length)+";1H"+lines.join("\r\n")));
}
function message(content) {detail.messages.push({id:"m"+detail.messages.length,kind:"text",role:"user",content});}
await run(async({browser,base,state})=>{
  const p=await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
  p.setDefaultTimeout(7500);
  const btn=name=>p.getByRole("button",{name,exact:true});
  const field=p.getByLabel("消息",{exact:true});
  const ready=()=>p.getByText("已同步 · 文本",{exact:true}).waitFor();
  await p.routeWebSocket("**/shell",ws=>{
    ws.onClose(()=>{if(active===ws)active=undefined;});
    ws.onMessage(raw=>{
      const f=JSON.parse(raw);frames.push(f);
      if(f.type==="init"){
        assert.equal(f.sessionId,id);
        assert(!active,"旧写连接未释放");active=ws;connections++;
        ws.send(JSON.stringify({type:"ready",sessionId:id}));
        if(f.purpose==="claude")paint();
      }
      if(f.type!=="input")return;
      assert.equal(active,ws);
      if(f.data.startsWith("\x1b[200~")) {paste=f.data.slice(6,-6);return;}
      if(f.data==="\x1b[B"){focus++;paint(mutation?"approval changed":screen);return;}
      if(f.data===" "){checked=true;paint();return;}
      if(f.data==="\r"){
        if(screen!=="ready"){entered.push([screen,focus,checked]);paint(screen==="one"?"many":"ready");return;}
        entered.push(paste);
        if(paste==="/goal clear")detail.goal={...detail.goal,status:"cleared",event:"stop"};
        else if(paste==="/goal 测试")detail.goal={...detail.goal,status:"active",event:"resumed"};
        else if(paste!=="中文一次")message(paste);
        paste="";paint();
      }
    });
  });
  await p.goto(base+"/#/list");
  await p.locator(".terminal-session .enter").click();
  await ready();
  await field.fill("中文一次");
  await btn("发送").evaluate(b=>{b.click();b.click();});
  await until(()=>entered.length===1);
  assert.equal(await field.inputValue(),"中文一次");
  await active.close();active=undefined;
  await until(()=>connections===2);
  await btn("打开终端").click();await until(()=>!active);
  await btn("连接").click();await until(()=>connections===3);
  await btn("对话").click();await until(()=>connections===4);
  assert.equal(await field.inputValue(),"中文一次");
  assert.deepEqual(entered,["中文一次"]);
  message("中文一次");await until(async()=>!await field.inputValue());
  await ready();
  for(const [label,command,prop,value] of [["Haiku","/model haiku","model","haiku"],["高","/effort high","effort","high"]]){
    await p.locator(".model-summary").click();
    if(prop==="model")await p.locator(".model-picker-list button").filter({hasText:label}).click();
    else await btn(label).click();
    await until(()=>entered.includes(command));
    await btn("已核对").waitFor();
    await p.waitForTimeout(1650); // 一次历史轮询后只有命令回显，不能解除待确认。
    assert(await btn("已核对").isVisible());
    detail.settingReceipt={event:"event-"+prop,command};
    detail.session[prop]=value;
    await ready();
    assert((await p.locator(".model-summary").innerText()).includes(value));
  }
  await btn("技能与命令").click();
  await p.locator(".palette-row").filter({hasText:"demo"}).click();
  await p.keyboard.press("Escape");
  await field.fill("执行");
  await btn("发送").click();await until(()=>entered.includes("/demo 执行"));await ready();
  paint("approval original");
  await btn("2. No").waitFor();
  const before=frames.length;
  await btn("收起提示").click();
  await btn("查看并处理 Claude 提示").waitFor();assert.equal(frames.length,before);
  await btn("查看并处理 Claude 提示").click();
  mutation=true;await btn("2. No").click();
  await p.getByText("提示内容已变化，请重新选择。").waitFor();
  assert.equal(frames.at(-1).data,"\x1b[B");mutation=false;
  await btn("2. No").click();await ready();
  assert.deepEqual(entered.at(-1),["approval changed",1,false]);
  paint("one");await p.getByRole("radio").nth(1).check();
  await btn("提交回答").click();
  await p.getByRole("checkbox").first().check();
  assert.deepEqual(entered.at(-1),["one",1,false]);
  await btn("提交回答").click();await ready();
  assert.deepEqual(entered.at(-1),["many",3,true]);
  detail.goal={event:"start",status:"active",objective:"测试",timeUsedSeconds:1};
  await btn("暂停").click();await btn("继续").click();
  await btn("暂停").waitFor();assert.equal(detail.goal.event,"resumed");
  assert.deepEqual(goals,[{event:"stop",status:"paused"}]);
  assert.deepEqual(entered.slice(-2),["/goal clear","/goal 测试"]);
  assert.equal(await btn("文件").count(),0);
  assert(!state.requests.some(r=>r.endsWith("/files")));
  assert.deepEqual(state.writes,[basePath+"/goal"]);
  active.send(JSON.stringify({type:"error",code:"SESSION_EXITED"}));
  await p.getByText(/终端进程已退出/).waitFor();
  const count = connections;
  await p.evaluate(() => window.dispatchEvent(new Event("online")));
  await p.waitForTimeout(1600);
  assert.equal(connections, count);
  assert.equal(await btn("重新连接").count(),0);
  console.log("模拟 Windows 中文、待确认草稿、重连、互斥、模型与强度回执、技能、提示变化、编号、单选、多选和目标通过");
},(path,req,res,state)=>{
  if(path.endsWith("/capabilities"))return {platform:"windows",bootId:"test",assetRevision:state.revision,protocolVersion:2,
    capabilities:{contractVersion:1,terminalWrite:true,claudeHistory:true,claudeChat:true,preferences:true}};
  if(path.endsWith("/providers/dedicated"))return {sessions:[row]};
  if(path===basePath+"/history")return detail;
  if(path===basePath+"/skills")return {skills:[{id:"demo",name:"demo",scope:"user"}]};
  if(path.endsWith("/claude/models"))return {models:["sonnet","haiku"].map(value=>({value,displayName:value==="haiku"?"Haiku":"Sonnet",efforts:["high"]}))};
  if(path===basePath+"/goal"){
    let raw="";req.on("data",c=>raw+=c);req.on("end",()=>{
      const request=JSON.parse(raw);goals.push(request);assert.equal(request.event,detail.goal.event);
      detail.goal.status=request.status;res.writeHead(200,{"content-type":"application/json"});res.end('{"ok":true}');
    });return false;
  }
});
