import assert from "node:assert/strict";
import { run } from "./server.mjs";

const full = {contractVersion:1, terminalWrite:true, taskRead:true, taskWrite:true,
  taskModels:true,taskGoal:true,taskArchive:true,taskTerminal:true,codexControl:true, claudeChat:true, fileRead:true, mirrorRead:true, notifications:true, quota:true, preferences:true};
const scenarios = [
  ["首版 Windows", "windows", {terminalWrite:true}, false, true],
  ["旧 Linux", "linux", {terminalWrite:true}, true, true],
  ["完整", "windows", full, true, true],
  ["缺 Codex", "windows", full, true, false],
  ["仅共享任务", "linux", full, true, false, true],
  ["只读", "windows", {...full,terminalWrite:false,taskWrite:false,preferences:false}, true, true],
  ["缺字段", "linux", {contractVersion:1,terminalWrite:true}, false, true],
];
for (const [name, platform, capabilities, advanced, codex, tasksOnly] of scenarios) {
  await run(async ({browser,base,state})=>{
    const page = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844}});
    page.setDefaultTimeout(5000);
    await page.goto(base+"/#/list");
    await page.locator("nav").waitFor();
    assert.deepEqual(await page.locator("nav button").allTextContents(),["终端","Codex","状态","个人"]);
    assert.equal(await page.locator(".list .primary").isEnabled(),capabilities.terminalWrite);
    await page.locator("nav button").nth(1).click();
    await page.locator(".codex h1").waitFor();
    assert.equal(await page.locator(".codex .logo[aria-label]").count(),advanced?1:0);
    await page.locator("nav button").nth(3).click();
    await page.getByText("测试账户", {exact:true}).waitFor();
    assert.equal(await page.locator(".settings-capture").count(), 0);
    await page.getByRole("button", {name:"设置", exact:true}).click();
    assert.equal(await page.locator(".settings-capture").count(),advanced?1:0);
    if (advanced && capabilities.preferences)
      await page.locator(".settings-toggle input:enabled").waitFor();
    if (advanced) assert.equal(await page.locator(".settings-toggle input").isEnabled(),!!capabilities.preferences);
    await page.goto(base+"/#/new");
    const directory = capabilities.terminalWrite ? page.waitForRequest("**/api/providers/fs/dir-suggestions?*") : Promise.resolve();
    await page.locator(".providers").waitFor();
    assert.equal(await page.locator(".providers button").nth(1).isEnabled(),(codex || !!tasksOnly) && capabilities.terminalWrite);
    await directory;
    for(const path of ["/api/jmux/sessions","/api/jmux/codex-tasks","/api/jmux/codex-tasks/catalog",
        "/api/jmux/status/claude-quota","/api/settings/notification-preferences"]) {
      assert.equal(state.requests.includes(path),advanced, name+" "+path);
    }
    assert.equal(state.requests.includes("/api/providers/dedicated"),capabilities.terminalWrite);
    assert.equal(state.requests.includes("/api/providers/models"),advanced && (codex || !!tasksOnly) && capabilities.terminalWrite);
    if (tasksOnly) {
      await page.getByRole("button",{name:"创建 Codex 任务"}).waitFor();
      await page.goto(base+"/#/new/codex-terminal");
      assert(await page.getByRole("button",{name:"创建专用会话"}).isDisabled());
    }
    assert.deepEqual(state.writes,[]);
    console.log(name,"通过");
  }, (path,req,res,state)=>{
    if(path==="/api/jmux/capabilities")return {platform,capabilities,protocolVersion:2,bootId:"test",assetRevision:state.revision,
      providers:{codex:{available:codex,kinds:codex?["terminal","codex"]:tasksOnly?["codex"]:[]},claude:{available:true,kinds:["terminal"]}}};
    if(path==="/api/auth/user")return {credentialId:"test",user:{username:"测试账户"}};
    if(path==="/api/auth/devices")return {devices:[{id:"test"}]};
    if(path==="/api/settings/notification-preferences")return {preferences:{events:{stop:false}}};
    if(path==="/api/jmux/status/claude-quota")return {claude:{capture:"off"}};
    if(path.startsWith("/api/jmux/codex-tasks"))return {tasks:[]};
    if(path==="/api/providers/dedicated" || path==="/api/jmux/sessions")return {sessions:[]};
  });
}
