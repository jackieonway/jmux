// Chromium 触屏、文件选择器和独立 HTTP / WS 协议夹具。磁盘 ACL 与清理由原生测试核对。
import assert from "node:assert/strict";
import { run } from "./server.mjs";

const MiB = 1024 * 1024;
const claude = {id:"session", provider:"claude", claudeSessionId:"session", title:"专用 Claude", cwd:"C:\\附件"};
const task = {id:"thread", title:"Codex", cwd:claude.cwd, status:"idle", revision:1,
  attachment:"bound", activeTurnId:null,lastStoredTurnId:"last", actions:["send"],prompts:[],messages:[]};
const history = {session:claude,messages:[],hasMore:false,cursorLost:false};
const sessionApi = "/api/providers/dedicated/session";
const threadApi = "/api/jmux/codex-tasks/thread";
const inputs = [], operations = new Set(), stages = [], replies = [], tasks = [];
const note = "附件草稿";
const imagePath = "C:\\private\\image.png";
let socket,held,taskSocket;
async function until(predicate) {
  for (let i=0;i<250;i++) {
    if (await predicate()) return;
    await new Promise(resolve => setTimeout(resolve,40));
  }
  throw Error("等待上传回执超时");
}

await run(async ({browser,base})=>{
  const p=await browser.newPage({locale:"zh-CN",isMobile:true,hasTouch:true,viewport:{width:390,height:844}});
  p.setDefaultTimeout(10000);
  const button = name => p.getByRole("button",{name,exact:true});
  const draft=p.getByLabel("消息",{exact:true});
  const ready=()=>p.getByText("已同步 · 文本",{exact:true}).waitFor();
  const selection=p.locator(".selection button");
  const twice = el => el.evaluate(b=>{b.click();b.click();});
  await p.routeWebSocket("**/shell",ws=>ws.onMessage(raw=>{
    const f=JSON.parse(raw);
    if(f.type==="init"){
      assert.equal(f.purpose,"claude");
      assert.equal(f.sessionId,claude.id);
      socket=ws;
      ws.send(JSON.stringify({type:"ready",sessionId:claude.id}));
      ws.send(Buffer.from("\x1b[2J\x1b[23;1H❯  \r\n? for shortcuts"));
    }
    if(f.type==="input"){
      assert.equal(socket,ws);
      inputs.push(f.data);
    }
  }));
  await p.routeWebSocket("**/ws",ws=>{
    taskSocket=ws;
    ws.onMessage(raw=>{
      const sub=JSON.parse(raw);
      assert.equal(sub.threadId,task.id);
      ws.send(JSON.stringify({kind:"task.snapshot",threadId:task.id,revision:1}));
    });
    ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"fixture"}));
  });
  const png = await p.evaluate(()=>document.createElement("canvas").toDataURL().split(",")[1]);
  const photo = {name:"photo.png",mimeType:"image/png",buffer:Buffer.from(png,"base64")};
  const file = (name,size=1)=>({name,mimeType:"application/octet-stream",buffer:Buffer.alloc(size,97)});
  const pick = async files=>{
    const wait=p.waitForEvent("filechooser");
    await p.getByLabel("添加文件").tap();
    const chooser=await wait;
    assert(chooser.isMultiple());
    await chooser.setFiles(files);
  };
  // 使用实际 FileReader 的 Base64 长度和中文 UTF-8 开销，构造刚好 25 MiB 以及多 1 字节的请求。
  const boundaries = async codex=>{
    const error=p.getByText("最多 4 个文件，每个 ≤10 MiB",{exact:true});
    await pick([file("oversize",10*MiB+1)]);
    await error.click();
    assert.equal(await selection.count(),0);
    const files=[photo,file("ten.bin",10*MiB),file("a.txt",5)];
    const body={operationId:"0".repeat(36),images:[{name:photo.name,mediaType:photo.mimeType,data:png}],
      attachments:[{name:"ten.bin",mediaType:files[1].mimeType,data:""},
        {name:"a.txt",mediaType:files[2].mimeType,data:"YWFhYWE="},
        {name:"tail",mediaType:files[1].mimeType,data:""}]};
    if(codex) Object.assign(body,{text:note,attachment:task.attachment,expectedTurnId:null,lastStoredTurnId:task.lastStoredTurnId});
    const remaining=25*MiB-Buffer.byteLength(JSON.stringify(body))-4*Math.ceil(10*MiB/3);
    const tail="tail"+"x".repeat(remaining%4);
    const size=Math.floor(remaining/4)*3;
    assert(size>0 && size<=10*MiB);
    await pick([...files,file(tail+"x",size)]);
    await until(async()=>await selection.count()===4);
    await pick([file("fifth")]);
    await error.click();
    assert.equal(await selection.count(),4);
    await (codex?p.locator("#send"):button("发送")).click();
    await p.getByText(codex?/未发送。请检查文件/:/发送未确认，请检查终端/).waitFor();
    assert.equal(codex?tasks.length:stages.length,0);
    assert.equal(await selection.count(),4);
    await button("移除"+tail+"x").click();
    await pick([file(tail,size)]);
    assert.equal(await selection.count(),4);
  };
  await p.goto(base+"/#/list");
  await p.locator(".terminal-session .enter").click();
  await ready();
  await draft.fill(note);
  await boundaries(false);
  await twice(button("发送"));
  await until(()=>held);
  const previous=socket;
  await previous.close();
  await until(()=>socket!==previous);
  held();
  await until(()=>replies.length===1);
  await ready();
  assert.deepEqual(replies,[{stageId:"stage-1",action:"cancel"}]);
  assert.equal(await draft.inputValue(),note);
  assert.equal(await selection.count(),4);
  assert.equal(inputs.length,0);
  // 暂存成功但派发结果未知，不重放，不在新连接上粘贴。
  await twice(button("发送"));
  await until(()=>replies.length===2);
  await p.getByText(/发送未确认，请检查终端/).waitFor();
  assert.equal(await draft.inputValue(),note);
  assert.equal(await selection.count(),4);
  assert.equal(inputs.length,0);
  await ready();
  await twice(button("发送"));
  await until(()=>inputs.includes("\r"));
  assert.deepEqual(stages,[25*MiB,25*MiB,25*MiB]);
  assert.deepEqual(replies.slice(1),[{stageId:"stage-2",action:"dispatch"},{stageId:"stage-3",action:"dispatch"}]);
  assert.equal(inputs.length,3);
  assert.equal(inputs[0],"\x1b[200~"+imagePath+"\x1b[201~");
  assert(inputs[1].startsWith("\x1b[200~"+note+"\n\n用户上传的附件"));
  assert(inputs[1].includes("ten.bin: C:\\private\\ten.bin"));
  const written=inputs[1].slice(6,-6);
  const sent=socket;
  await sent.close();
  await until(()=>socket!==sent);
  assert.equal(await draft.inputValue(),note);
  assert.equal(await selection.count(),4);
  history.messages.push({id:"receipt",kind:"text",role:"user",content:written});
  await until(async()=>!await draft.inputValue());
  assert.equal(await selection.count(),0);
  assert.equal(inputs.length,3);
  assert.equal(stages.length,3);
  await p.goto(base+"/#/codex-task/thread");
  const live=()=>p.locator("[data-phase=live]").waitFor();
  await live();
  await p.fill("#msg",note);
  await boundaries(true);
  await twice(p.locator("#send"));
  await until(()=>tasks.length===1);
  await until(async()=>await selection.count()===0);
  assert.equal(await p.inputValue("#msg"),"");
  assert.deepEqual(tasks,[25*MiB]);
  await p.fill("#msg",note);
  await pick([photo,file("notes.txt",5)]);
  await twice(p.locator("#send"));
  await p.getByText(/结果未知/).waitFor();
  const old=taskSocket;
  await old.close();
  await until(()=>taskSocket!==old);
  await live();
  assert.equal(tasks.length,2);
  assert.equal(await p.inputValue("#msg"),note);
  assert.equal(await selection.count(),2);
  assert.equal(operations.size,5);
  console.log("Windows 两条附件链路的图片和普通文件、4 件、10 MiB、25 MiB 精确边界与超限、断线取消、回执、未知结果和草稿保留通过");
},(path,req,res,state)=>{
  if(path.endsWith("/capabilities"))return {platform:"windows",protocolVersion:2,assetRevision:state.revision,bootId:"fixture",
    capabilities:{contractVersion:1,taskRead:true,codexControl:true,taskWrite:true,terminalWrite:true,upload:true,claudeChat:true,claudeHistory:true}};
  if(path.endsWith("/providers/dedicated"))return {sessions:[claude]};
  if(path===sessionApi+"/history")return history;
  if(path.endsWith("/claude/models"))return {models:[]};
  if(path===threadApi)return task;
  if(path===threadApi+"/release")return {};
  if(path!==sessionApi+"/attachments" && path!==threadApi+"/messages")return;
  assert.equal(req.method,"POST");
  assert.equal(req.headers["x-jmux-boot"],"fixture");
  const chunks=[];
  req.on("data",b=>chunks.push(b));
  req.on("end",()=>{
    const bytes=Buffer.concat(chunks);
    const data=JSON.parse(bytes);
    const reply=(value,status=200)=>res.writeHead(status,{"content-type":"application/json"}).end(JSON.stringify(value));
    if(data.action){
      assert.equal(path,sessionApi+"/attachments");
      replies.push(data);
      if(data.action==="cancel")return reply({ok:true});
      if(data.stageId==="stage-2")return reply({code:"UNKNOWN"},502);
      return reply({images:[imagePath],attachments:["ten.bin","a.txt","tail"].map(name=>({name,path:"C:\\private\\"+name}))});
    }
    assert.match(data.operationId,/^[\da-f-]{36}$/);
    assert(!operations.has(data.operationId));
    operations.add(data.operationId);
    assert.equal(data.images.length,1);
    assert.equal(data.images[0].name,"photo.png");
    assert.equal(Buffer.from(data.images[0].data,"base64").subarray(1,4).toString(),"PNG");
    if(data.attachments.length===3){
      assert.equal(Buffer.from(data.attachments[0].data,"base64").length,10*MiB);
      assert.equal(Buffer.from(data.attachments[1].data,"base64").toString(),"aaaaa");
    }else assert.equal(data.attachments[0].name,"notes.txt");
    if(path===threadApi+"/messages"){
      tasks.push(bytes.length);
      assert.equal(data.text,note);
      assert.equal(data.expectedTurnId,null);
      assert.equal(data.lastStoredTurnId,task.lastStoredTurnId);
      assert.equal(data.attachment,task.attachment);
      return res.writeHead(tasks.length===1?204:502).end();
    }
    stages.push(bytes.length);
    const stageId="stage-"+stages.length;
    if(stages.length===1)held=()=>reply({stageId});
    else reply({stageId});
  });
  return false;
});
