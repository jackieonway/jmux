import assert from "node:assert/strict";
import { run } from "./server.mjs";

const local = {id:"local",name:"本地项目",order:1};
const remote = {id:"repo",name:"远程项目甲",order:0};
const api = "/api/jmux/codex-remote";
const hosts = ["one","two"].map(id=>({id,hostKey:id,account:true,label:id,host:id,available:true,archiveRead:true}));
await run(async ({browser,base})=>{
  const page=await browser.newPage({locale:"zh-CN",viewport:{width:360,height:800}});
  page.setDefaultTimeout(6000);
  await page.goto(base+"/#/codex");
  const names=page.locator(".project-name");
  await names.nth(3).waitFor();
  assert.deepEqual(await names.allTextContents(),["远程项目甲","本地项目","远程项目乙","other"]);
  const first=page.locator(".project").first();
  await first.locator(".project-toggle").click();
  assert.equal(await first.locator(".task-card").count(),2);
  assert.deepEqual((await first.locator(".project-location").allTextContents()).sort(),["/src/repo","/src/repo/sub"]);
  await page.getByRole("searchbox").fill("项目甲");
  assert.equal(await names.count(),1);
  await page.getByRole("searchbox").fill("");
  local.name="本地已改名";
  remote.name="远程已改名";
  await page.getByRole("button",{name:"刷新",exact:true}).click();
  await names.filter({hasText:"本地已改名"}).waitFor();
  await names.filter({hasText:"远程已改名"}).waitFor();
  assert.equal(await names.count(),4);
  console.log("桌面项目名称、跨主机隔离、子目录分组、排序、搜索和改名刷新通过");
},(path,req,res,state)=>{
  if(path.endsWith("/capabilities")) return {
    protocolVersion:2,assetRevision:state.revision,bootId:"test",platform:"windows",
    capabilities:{contractVersion:1,taskRead:true,remoteCodex:true,codexControl:true},
  };
  if(path.endsWith("/codex-tasks")) return {tasks:[]};
  if(path.endsWith("/codex-tasks/catalog"))return {tasks:[
    {id:"local-task",title:"会话",cwd:"C:/repo",desktopProject:local},
    {id:"unknown",title:"未关联",cwd:"C:/other"},
  ]};
  if(path===api)return {workspaces:hosts};
  if(path.startsWith(api+"/summary/")){
    const id=path.split("/").at(-1);
    const desktopProject=id==="one"?remote:{...remote,name:"远程项目乙",order:2};
    const threads=["/src/repo","/src/repo/sub"].map((cwd,i)=>({
      id:"thread"+i,cwd,desktopProject,title:"远程会话"+i,status:"idle",updatedAt:10,
    }));
    return {projects:[{id,threads,hasMore:false}]};
  }
});
