import assert from "node:assert/strict";
import {run} from "./server.mjs";
const child="12345678-1234-4234-8234-123456789abc";
await run(async ({browser,base}) => {
  const p=await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}}); p.setDefaultTimeout(5000);
  await p.routeWebSocket("**/ws", ws => {ws.onMessage(() => ws.send(JSON.stringify({kind:"task.snapshot",revision:1,threadId:"one"}))); ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"demo"}));});
  await p.goto(base+"/#/codex-task/one");
  await p.locator("[data-phase=live]").waitFor();
  await p.getByText("回答：选项甲",{exact:false}).waitFor();
  assert(!((await p.locator(".timeline").innerText()).includes("<send_user_message_question_reply>")));
  await p.getByText("文件变更",{exact:true}).click();
  assert.match(await p.locator(".tool-output").first().innerText(),/\+new code/);
  await p.getByText("子智能体",{exact:true}).click();
  assert((await p.getByRole("link",{name:new RegExp(child)}).getAttribute("href")).includes(child));
  console.log("文件变更差异与子智能体详情入口通过");
}, (path,req,res,state) => {
  if(path.endsWith("capabilities")) return {protocolVersion:2,assetRevision:state.revision,bootId:"demo",capabilities:{taskWrite:true}};
  if(path.endsWith("/one")) return {id:"one",revision:1,attachment:"v",status:"idle",activeTurnId:null,lastStoredTurnId:"turn",actions:["send"],prompts:[],messages:[{id:"reply",turnId:"turn",type:"userMessage",content:[{text:'<send_user_message_question_reply>[{"question":"请选择","answer":"选项甲"}]</send_user_message_question_reply>'}]},{id:"change",turnId:"turn",type:"fileChange",changes:[{path:"src/a.ts",kind:"update",diff:"+new code"}]},{id:"agent",turnId:"turn",type:"collabAgentToolCall",agentTool:"spawnAgent",receiverThreadIds:[child],agentsStates:{[child]:{status:"running"}}}]};
  if(path.endsWith("/release"))return {};
});
