import assert from "node:assert/strict";
import { run } from "./server.mjs";
await run(async ({browser,base}) => {
  const p = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844},hasTouch:true});
  p.setDefaultTimeout(5000);
  await p.routeWebSocket("**/ws", ws => { ws.onMessage(() => ws.send(JSON.stringify({kind:"task.snapshot",revision:1,threadId:"one"}))); ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"demo"})); });
  await p.goto(base + "/#/codex");
  const group = p.getByRole("button",{name:/\/demo.*1/});
  await group.waitFor(); await group.click(); assert.equal(await p.locator(".task-card").count(),0); await group.click();
  await p.locator(".task-card").click(); await p.locator("[data-phase=live]").waitFor();
  await p.locator(".goal-bar").waitFor();
  assert(await p.locator(".goal-bar").evaluate(bar => bar.clientHeight < 60 && bar.scrollWidth <= bar.clientWidth && getComputedStyle(bar.querySelector(".goal-text")).whiteSpace === "nowrap"));
  await p.getByRole("button",{name:"编辑",exact:true}).click();
  const goal = p.locator(".goal-editor textarea"); assert.equal(await goal.inputValue(),"原始目标\n第二行");
  await goal.fill("目标 @"); await p.getByRole("option",{name:/dir\//}).click(); assert.match(await goal.inputValue(), /@\/demo\/dir/);
  await goal.fill("故意使回执不符");
  await p.getByRole("button",{name:"保存目标"}).click();
  await p.getByText(/目标操作未确认/).waitFor();
  assert.equal(await goal.inputValue(),"故意使回执不符");
  await p.getByRole("button",{name:"取消",exact:true}).click();
  await p.fill("#msg","@deep");
  await p.getByRole("option",{name:"dir/nested/deep.txt"}).waitFor();
  await p.getByRole("option",{name:"dir/nested/deep.txt"}).click();
  assert.match(await p.inputValue("#msg"), /@deep\.txt/);
  await p.fill("#msg","$"); await p.getByRole("option",{name:/my-skill/}).click(); assert.match(await p.inputValue("#msg"),/\$my-skill/); assert.equal(await p.locator(".selection").getByText("my-skill ×").count(),1);
  await p.fill("#msg","/review"); await p.getByRole("option",{name:"/review"}).click(); await p.getByRole("button",{name:/审查未提交更改/}).waitFor(); await p.getByRole("button",{name:"关闭",exact:true}).click();
  await p.fill("#msg","/goal");
  await p.getByRole("option", {name:"/goal"}).click();
  const goalSheet = p.getByRole("dialog", {name:"内置命令"});
  await goalSheet.getByText("设置持续目标",{exact:true}).waitFor();
  assert(await goalSheet.getByRole("button", {name:"设置目标"}).isDisabled());
  assert.equal(await goalSheet.locator(".option-tabs").count(),0);
  await goalSheet.getByLabel("目标内容").fill("验证键盘弹出与收起");
  await goalSheet.getByRole("button", {name:"设置目标"}).click();
  await goalSheet.getByText("目标已设置：验证键盘弹出与收起",{exact:true}).waitFor();
  assert(await goalSheet.getByRole("button", {name:"已保存"}).isDisabled());
  await goalSheet.getByRole("button", {name:"关闭"}).click();
  const summary = p.locator("details summary").first(); assert.equal(await summary.locator("span").evaluate(e => getComputedStyle(e).whiteSpace),"nowrap"); await summary.click(); assert.match(await p.locator(".tool-output").first().innerText(),/完整命令/);
  await p.fill("#msg","请检查@dpxt"); await p.getByRole("option",{name:"dir/nested/deep.txt"}).waitFor();
  await p.goto(base + "/#/codex");
  const card = p.locator(".task-swipe"); await card.waitFor();
  await card.dispatchEvent("touchstart", {touches:[{identifier:1,clientX:300,clientY:200}]});
  await card.dispatchEvent("touchend", {changedTouches:[{identifier:1,clientX:200,clientY:200}]});
  await p.getByRole("button",{name:"归档",exact:true}).click();
  await card.waitFor({state:"detached"});
  console.log("项目折叠、目标回显、引用建议、命令详情与模糊匹配通过");
}, (path,req,res,state) => {
  if(path.endsWith("capabilities")) return {protocolVersion:2,assetRevision:state.revision,bootId:"demo",capabilities:{taskWrite:true}};
  if(path.endsWith("/codex-tasks")) return {tasks:[{id:"one",title:"测试会话",cwd:"/demo",status:"idle"}]};
  if(path.endsWith("/catalog")) return {tasks:[]};
  if(path.endsWith("/one")) return {id:"one",title:"测试会话",cwd:"/demo",revision:1,attachment:"v",status:"idle",activeTurnId:null,lastStoredTurnId:"turn",actions:["send"],prompts:[],messages:[{id:"cmd",turnId:"turn",type:"commandExecution",command:"完整命令\n第二行",output:"输出"}]};
  if(path.endsWith("/goal")) return {goal:{objective:"原始目标\n第二行",status:"active",timeUsedSeconds:0}};
  if(path.endsWith("/skills")) return {skills:[{id:"s1",name:"my-skill"}]};
  if(path.endsWith("/files")) {
    const chunks = [];
    req.on("data", b => chunks.push(b));
    req.on("end", () => {
      const body = JSON.parse(Buffer.concat(chunks).toString());
      if(body.query === "deep" || body.query === "dpxt")
        return void res.end(JSON.stringify({entries:[{kind:"file",name:"deep.txt",path:"dir/nested/deep.txt"}],hasMore:false}));
      res.end(JSON.stringify({entries:[{name:"dir",kind:"directory"},{name:"a.txt",kind:"file"}],hasMore:false}));
    });
    return false;
  }
  if(path.endsWith("/models")) return {models:[]};
  if(path.endsWith("/sessions")) return {sessions:[{id:"term1",provider:"codex",title:"终端一",projectPath:"/demo"}]};
  if(path.endsWith("/release")) return {};
  if(path.endsWith("/commands")) {
    let raw = ""; req.on("data", chunk => raw += chunk); req.on("end", () => {
      const body = JSON.parse(raw);
      if (body.command === "goal") {
        if (body.objective === "故意使回执不符")
          return void res.end(JSON.stringify({result:{goal:{objective:"不一致"}}}));
        assert.equal(body.objective, "验证键盘弹出与收起");
        assert.equal(body.attachment,"v");
        res.end(JSON.stringify({result:{goal:{objective:body.objective}}}));
      } else res.end(JSON.stringify({ok:true}));
    }); return false;
  }
});
