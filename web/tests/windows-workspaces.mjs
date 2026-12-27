import assert from "node:assert/strict";
import { run } from "./server.mjs";

const roots = [{id:"one",path:"C:\\工作区 甲"}, {id:"two",path:"C:\\工作区 乙"}];
const name = "同名 项目", project = root => root.path + "\\" + name;
const posts = [];
await run(async ({browser,base}) => {
  const page = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844},hasTouch:true});
  page.setDefaultTimeout(6000);
  const button = name => page.getByRole("button",{name,exact:true});
  await page.goto(base+"/#/new");
  await page.getByLabel("名称").fill("fixture");
  assert(await button("创建专用会话").isDisabled());
  await button("选择目录").click();
  await button("C:\\").waitFor();
  assert(await button("D:\\").isDisabled());
  await button("C:\\").click();
  await button(roots[0].path).click();
  await button(name).click();
  await button("使用此目录").click();
  assert.equal(await button("选择目录").innerText(),project(roots[0]));
  await button("选择目录").click();
  await button("C:\\").click();
  await button(roots[1].path).click();
  assert(await button("使用此目录").isDisabled());
  await button("下一页").click();
  await button(name).waitFor();
  await button("上一页").click();
  await button("隐藏目录").click();
  await page.getByLabel("搜索子目录").fill("隐藏");
  await button(".隐藏").waitFor();
  const input = page.getByLabel("目录路径");
  await input.fill(project(roots[0]));
  await page.getByRole("alert").waitFor();
  assert(await button("使用此目录").isDisabled());
  await input.fill(project(roots[1]).replaceAll("\\","/"));
  await button("使用此目录").click();
  assert.equal(await button("选择目录").innerText(),project(roots[1]));
  await button("创建专用会话").click();
  await button("确认创建").click();
  await page.getByText("目录已变化，请重新选择。").waitFor();
  assert.equal(posts.length,1);
  assert.equal(posts[0].rootId,"two");
  assert.equal(posts[0].cwd,project(roots[1]));
  assert.equal(posts[0].directoryId,"two-project");
  console.log("多工作区选择、分页、搜索、隐藏目录、手输规范路径和过期目标通过");
},(path,req,res,state)=>{
  if (path === "/api/jmux/capabilities") return {
    platform:"windows",protocolVersion:2,assetRevision:state.revision,bootId:"test",
    providers:{codex:{available:true,kinds:["terminal"]}},capabilities:{terminalWrite:true},
  };
  if (path === "/api/providers/fs/dir-suggestions") {
    const args = new URL(req.url,"http://localhost").searchParams;
    assert(!args.has("scope"));
    const root = roots.find(r=>r.id===(args.get("rootId")??"one"));
    const prefix = args.get("prefix").replaceAll("/","\\");
    const top = ["~",root.path].includes(prefix);
    if (!top && prefix!==project(root)) return;
    let names = root.id === "one" ? [name] : [...Array.from({length:50},(_,i)=>"p"+i),name];
    if (args.get("hidden")==="1") names.push(".隐藏");
    names = top ? names.filter(n=>n.includes(args.get("q"))) : [];
    const start = Number(args.get("page")) * 50;
    const entries = names.slice(start,start+50).map(name=>({name,path:root.path+"\\"+name}));
    return {data:{roots,drives:["C:\\","D:\\"],rootId:root.id,home:root.path,current:top?root.path:project(root),
      parent:top?null:root.path,directoryId:root.id+(top?"-root":"-project"),
      hasMore:names.length>start+50,entries,suggestions:entries.map(e=>e.path)}};
  }
  if (path==="/api/providers/dedicated" && req.method==="POST") {
    let data="";
    req.on("data",chunk=>data+=chunk);
    req.on("end",()=>{
      posts.push(JSON.parse(data));
      res.writeHead(409,{"content-type":"application/json"});
      res.end(JSON.stringify({code:"WORKSPACE_CHANGED"}));
    });
    return false;
  }
});
