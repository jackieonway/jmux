import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { run } from "./server.mjs";

const home = "C:\\Users\\Alex", target = "D:\\项目 甲";
const posts = [];
let polls = 0, offline = true;
const shots = process.env.JMUX_CAPTURE_DIR;
if (shots) await mkdir(shots, { recursive: true });

await run(async ({ browser, base }) => {
  const page = await browser.newPage({locale:"zh-CN", viewport:{width:393,height:852}, hasTouch:true});
  page.setDefaultTimeout(6000);
  const button = name => page.getByRole("button",{name,exact:true});
  const path = page.getByLabel("目录路径");
  const select = button("使用此目录");
  const capture = async name => {
    await page.waitForTimeout(250);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    if (shots) await page.screenshot({path:shots+"/"+name+".png"});
  };
  const ready = async expected => {
    await page.waitForFunction(() => document.querySelector(".directory-dialog .primary")?.disabled === false);
    assert.equal((await path.inputValue()).replaceAll("/","\\"),expected);
  };
  await page.goto(base+"/#/new");
  await page.getByLabel("名称").fill("fixture");
  assert.equal(polls,0);
  await button("选择目录").click();
  await button("C:\\").waitFor();
  await capture("account-drives");
  await button("刷新盘符").click();
  await button("E:\\").click();
  await page.getByRole("alert").waitFor();
  assert(await select.isDisabled());
  offline = false;
  await page.getByRole("alert").click();
  await ready("E:\\");
  await button("主目录").click();
  await ready(home);
  await path.fill("D:/项目 甲");
  await ready(target);
  await select.click();
  assert.equal(await button("选择目录").innerText(),target);
  await button("选择目录").click();
  await ready(target);
  await button("上一级").click();
  await ready("D:\\");
  await button("隐藏目录").click();
  await page.getByLabel("搜索子目录").fill("隐藏");
  await button(".隐藏").waitFor();
  await button("所有盘符").click();
  await button("C:\\").click();
  await ready("C:\\");
  await path.fill("C:\\slow");
  await page.waitForTimeout(220);
  await path.fill(target);
  await ready(target);
  await page.waitForTimeout(750);
  await ready(target);
  await page.setViewportSize({width:320,height:640});
  await capture("account-320");
  await page.setViewportSize({width:844,height:390});
  await select.scrollIntoViewIfNeeded();
  await select.click({trial:true});
  await capture("account-landscape");
  await page.setViewportSize({width:390,height:844});
  await path.fill("D:\\..\\x");
  await page.getByRole("alert").waitFor();
  assert(await select.isDisabled());
  await button("关闭").click();
  assert.equal(await button("选择目录").innerText(),target);
  await button("创建专用会话").click();
  await button("确认创建").click();
  await page.getByText("目录已变化，请重新选择。").waitFor();
  assert.equal(posts.length,1);
  assert.equal(posts[0].rootId,"drive:D:1");
  assert.equal(posts[0].directoryId,"id:"+target);
  assert.equal(posts[0].cwd,target);
  assert.equal(await page.getByLabel("名称").inputValue(),"fixture");
  console.log("账号盘符刷新、重试、跨盘粘贴、盘根、取消、迟到响应与过期创建通过");
},(path, req, res, state)=>{
  if(path==="/api/jmux/capabilities") return {
    platform:"windows",protocolVersion:2,assetRevision:state.revision,bootId:"fixture",
    providers:{codex:{available:true,kinds:["terminal"]}},capabilities:{terminalWrite:true,workspaceMode:"account"},
  };
  if(path==="/api/providers/fs/dir-suggestions"){
    const args=new URL(req.url,"http://localhost").searchParams;
    if(args.get("view")==="drives"){
      polls++;
      return {data:{home,drives:["C:\\","D:\\",...(polls>1?["E:\\"]:[])],roots:[],suggestions:[]}};
    }
    const disk=args.get("drive");
    assert(disk && /^[CDE]:$/.test(disk));
    const rootId="drive:"+disk+"1";
    if(args.has("rootId")) assert.equal(args.get("rootId"),rootId);
    if(disk==="E:" && offline) { res.writeHead(404); res.end("{}"); return false; }
    const current=args.get("prefix").replaceAll("/","\\");
    const root=disk+"\\";
    assert(current.startsWith(root));
    const entries=current===root && args.get("hidden")==="1"?[{name:".隐藏",path:root+".隐藏"}]:[];
    const data={home:root,current,rootId,directoryId:"id:"+current,parent:current===root?null:root,
      entries,suggestions:entries.map(e=>e.path),hasMore:false,exact:true};
    if(current.endsWith("slow")){
      setTimeout(()=>res.end(JSON.stringify({data})),700);
      return false;
    }
    return {data};
  }
  if(path==="/api/providers/dedicated" && req.method==="POST"){
    let data="";
    req.on("data",chunk=>data+=chunk);
    req.on("end",()=>{posts.push(JSON.parse(data));res.writeHead(409);res.end(JSON.stringify({code:"WORKSPACE_CHANGED"}));});
    return false;
  }
});
