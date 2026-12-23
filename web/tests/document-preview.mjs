import assert from "node:assert/strict";
import {run} from "./server.mjs";
const seen = [];
await run(async ({browser,base}) => {
  const p = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844},hasTouch:true}); p.setDefaultTimeout(5000);
  await p.routeWebSocket("**/ws", ws => {ws.onMessage(() => ws.send(JSON.stringify({kind:"task.snapshot",revision:1,threadId:"one"}))); ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"demo"}));});
  await p.goto(base+"/#/codex-task/one"); await p.locator("[data-phase=live]").waitFor();
  await p.getByRole("button",{name:"登录续期与设备会话管理方案"}).click();
  const dialog = p.getByRole("dialog",{name:"文档预览"});
  await dialog.getByRole("heading",{name:"文档标题"}).waitFor();
  assert.equal(seen[0].path,"/home/demo/sibling/docs/design.md"); assert.equal(seen[0].expectedRoot,"/home/demo/project"); assert.equal(seen[0].attachment,"v");
  await dialog.getByRole("button",{name:"相关文档"}).click(); await dialog.getByText("第二篇内容").waitFor(); assert.equal(seen[1].path,"/home/demo/sibling/docs/other.md");
  await dialog.getByRole("button",{name:"关闭"}).click(); assert.equal(await dialog.count(),0);
  await p.getByRole("button",{name:"缺失文档"}).click(); await p.getByRole("alert").getByText(/无法打开文档/).waitFor();
  console.log("手机文档链接、Markdown 预览、相对链接与读取失败提示通过");
}, (path,req,res,state) => {
  if(path.endsWith("capabilities")) return {protocolVersion:2,assetRevision:state.revision,bootId:"demo",capabilities:{taskWrite:true}};
  if(path.endsWith("/one")) return {id:"one",cwd:"/home/demo/project",revision:1,attachment:"v",status:"idle",activeTurnId:null,lastStoredTurnId:"turn",actions:["send"],prompts:[],messages:[{id:"m",turnId:"turn",type:"agentMessage",text:"[登录续期与设备会话管理方案](/home/demo/sibling/docs/design.md:12)\n\n[缺失文档](./missing.md)"}]};
  if(path.endsWith("/file")) {let data=""; req.on("data",x=>data+=x); req.on("end",()=>{const body=JSON.parse(data); seen.push(body); res.setHeader("Content-Type","application/json"); if(body.path.endsWith("missing.md")){res.statusCode=404; return res.end("{}");} res.end(JSON.stringify({content:body.path.endsWith("design.md")?"# 文档标题\n\n[相关文档](other.md)":"第二篇内容"}));}); return false;}
  if(path.endsWith("/goal")) return {goal:null};
  if(path.endsWith("/models")) return {models:[]};
  if(path.endsWith("/release")) return {};
});
