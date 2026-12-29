import assert from "node:assert/strict";
import { run } from "./server.mjs";

const api = "/api/jmux/codex-remote";
const workspaces = [
  {id:"disk",host:"Windows",path:"F:\\",platform:"windows",writable:true,available:true},
  {id:"limited",host:"Windows",path:"G:\\研发项目",platform:"windows",writable:true,available:true},
  {id:"linux",host:"Linux",path:"/",platform:"linux",writable:true,available:true},
  {id:"account-win",host:"Windows 账号",path:"F:\\现有项目",platform:"windows",account:true,writable:true,available:true},
  {id:"wsl",host:"WSL · Ubuntu",path:"/srv",platform:"linux",account:true,writable:true,available:true},
  {id:"account-linux",host:"Linux 账号",path:null,platform:"unknown",account:true,writable:true,available:true},
  {id:"offline",host:"失联",path:"/",platform:"linux",writable:true,available:false},
  {id:"read",host:"只读",path:"/",platform:"linux",writable:false,available:true},
];
const roots = [{id:"system",path:"C:\\"},{id:"code",path:"D:\\开发"}];
const posts = [];
let local = true;
let incorrect = true;
await run(async ({browser,base,state}) => {
  const page = await browser.newPage({locale:"zh-CN",viewport:{width:360,height:800},hasTouch:true});
  page.setDefaultTimeout(8000);
  const button = name => page.getByRole("button",{name,exact:true});
  const picker = button("选择目录");
  const prompt = page.getByLabel("初始提示");
  const model = page.getByLabel(/^模型/);
  const host = page.getByLabel("远程主机");
  const use = button("使用此目录");
  const create = button("创建 Codex 任务");
  const suggestions = async id => {
    assert.equal(await prompt.getAttribute("placeholder"), "$ 技能 · / 命令 · @ 文件");
    await prompt.fill("/");
    await page.getByRole("option",{name:"/review"}).waitFor();
    await page.getByRole("option",{name:"/goal"}).click();
    assert(await create.isDisabled());
    await prompt.fill("/goal 检查文档");
    assert(await create.isEnabled());
    await prompt.fill("$");
    await page.getByRole("option",{name:id+"-skill"}).click();
    assert.equal(await prompt.inputValue(),"$"+id+"-skill ");
    await prompt.press("End");
    await page.keyboard.insertText("@示例");
    await page.getByRole("option",{name:"src/示例.ts"}).click();
    await page.locator(".reference-tags").waitFor();
    assert.equal(await prompt.inputValue(),"$"+id+"-skill @示例.ts ");
  };
  const capture = async name => {
    const panel = page.locator(".directory-dialog");
    assert(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
    if (process.env.JMUX_PREVIEW_DIR) {
      await page.screenshot({path:process.env.JMUX_PREVIEW_DIR + "/" + name + ".png"});
    }
  };
  const confirm = async () => {
    await create.click();
    await page.getByRole("dialog").getByText(/Windows · F:/).waitFor();
    await button("确认创建").evaluate(b => { b.click(); b.click(); });
  };

  await page.goto(base+"/#/new");
  await model.selectOption("local");
  await page.getByLabel("权限").selectOption("full");
  await prompt.fill("本机私有草稿");
  assert(await create.isDisabled());
  await picker.click();
  await button("C:\\").waitFor();
  assert(await button("E:\\").isDisabled());
  await capture("new-local-drives");
  await button("C:\\").click();
  await use.click();
  assert.equal(await picker.innerText(),"C:\\");
  assert(!state.requests.some(url => url.includes("/directories?")));

  await picker.click();
  await button("远程").click();
  await host.selectOption("Windows");
  assert(await host.locator('option[value="失联"]').isDisabled());
  assert(await host.locator('option[value="只读"]').isDisabled());
  await button("H:\\").waitFor();
  assert(await button("H:\\").isDisabled());
  await capture("new-remote-drives");
  await button("G:\\").click();
  assert.equal(await page.locator(".workspace-results button").count(),1);
  await button("G:\\研发项目").click();
  await page.getByLabel("目录路径").fill("G:\\研发项目-同名");
  await page.getByText("路径不在所选授权目录内。").waitFor();
  assert(await use.isDisabled());

  // 切换主机即清空上一主机的路径。协议字段不一致时禁止沿用目录。
  await host.selectOption("Linux");
  assert.equal(await use.count(),0);
  await button("/").click();
  await page.getByRole("alert").waitFor();
  assert(await use.isDisabled());
  incorrect=false;
  await button("根目录 /").click();
  await page.getByText("没有匹配的子目录").waitFor();
  await capture("new-remote-linux");
  await use.click();
  assert.equal(await picker.innerText(),"Linux · /");
  assert.equal(await prompt.inputValue(),"");
  assert.equal(await model.inputValue(),"");
  assert.equal(await page.getByLabel("权限").inputValue(),"restricted");
  assert.equal(await model.locator('option[value="local"]').count(),0);
  assert(await create.isEnabled());
  await create.click();
  await page.getByText(/会创建空白 Codex 任务/).waitFor();
  await page.getByRole("dialog").getByText("返回",{exact:true}).click();
  // 本机没有 Claude，远程的独立检测结果只适用于已选主机。
  await page.getByRole("button",{name:/Claude.*远程可用/}).click();
  assert.equal(await picker.innerText(),"Linux · /");
  await model.locator('option[value="team/sonnet"]').waitFor({state:"attached"});
  assert.equal(await model.locator('option[value="remote-linux"]').count(),0);
  assert(await button("创建专用会话").isEnabled());
  await page.getByRole("button",{name:/Codex.*OpenAI/}).click();
  await suggestions("linux");
  await picker.click();
  await host.selectOption("Windows");
  await button("F:\\").click();
  await use.click();
  assert.equal(await picker.innerText(),"Windows · F:\\");
  assert.equal(await prompt.inputValue(),"");
  assert(await create.isEnabled());
  assert.equal(await page.locator(".reference-tags").count(),0);
  await suggestions("disk");
  await model.selectOption("remote-disk");
  await page.getByLabel("思考强度").selectOption("high");
  await confirm();
  await page.getByText(/远程创建被拒绝/).waitFor();
  assert.equal(posts.length,1);
  assert.equal(await prompt.inputValue(),"$disk-skill @示例.ts ");
  assert(await create.isDisabled());
  await picker.click();
  await host.selectOption("Windows");
  await button("F:\\").click();
  await use.click();
  await confirm();
  await page.waitForURL("**/#/codex-remote/disk/thread");
  assert.equal(posts.length,2);
  assert.notEqual(posts[0].operationId,posts[1].operationId);
  for (const body of posts) {
    assert(body.operationId);
    assert.deepEqual(body,{
      operationId:body.operationId, cwd:"F:\\", directoryId:"disk-id", name:"codex",
      permission:"restricted", fullAccess:false, prompt:"$disk-skill @F:\\src\\示例.ts ",
      skillIds:["disk-id-skill"], model:"remote-disk", effort:"high",
    });
  }

  await page.goto(base+"/?claude#/new");
  await picker.click();
  await button("远程").click();
  await host.selectOption("Linux");
  await button("/").click();
  await use.click();
  await page.getByRole("button",{name:/Claude.*远程可用/}).click();
  await model.selectOption({label:"远程 Sonnet"});
  await page.getByLabel(/^思考强度/).selectOption("high");
  await prompt.fill("hello remote");
  await button("创建专用会话").click();
  await button("确认创建").click();
  await page.waitForURL("**#/dedicated/ssh-id/terminal");
  assert.equal(posts.at(-1).cli,"claude");
  assert.equal(posts.at(-1).model,"team/sonnet");
  assert.equal(posts.at(-1).effort,"high");
  assert.equal(posts.at(-1).directoryId,"linux-id");
  assert.equal(posts.at(-1).prompt,"hello remote");
  // 即使本机禁用写入，远端写入仍由目标主机独立授权。
  local=false;
  const since=state.requests.length;
  await page.goto(base+"/?remote-only#/new");
  await picker.click();
  assert(await button("本地").isDisabled());
  await host.selectOption("Linux");
  await button("/").click();
  await use.click();
  await prompt.fill("仅在远程创建");
  assert(await create.isEnabled());
  assert(!state.requests.slice(since).some(url => url.startsWith("/api/providers/fs/") || url === "/api/providers/models"));
  assert(!state.writes.includes("/api/providers/dedicated"));
  assert(!state.writes.some(url=>url.startsWith("/api/providers/initial/")));
  assert.deepEqual(state.writes.filter(url => url.endsWith("/start")),[api+"/disk/start",api+"/disk/start",api+"/linux/start"]);
  // 从已知项目跨盘，或从没有任何已知项目的主机进入主目录和文件系统根。
  await picker.click();
  await host.selectOption("account-win");
  await button("X:\\").click();
  await page.getByLabel("目录路径").fill("X:\\外部项目");
  await use.click();
  assert.equal(await picker.innerText(), "Windows 账号 · X:\\外部项目");
  await picker.click();
  await host.selectOption("wsl");
  await page.getByText("没有匹配的子目录").waitFor();
  assert.equal(await page.getByLabel("目录路径").inputValue(),"/home/test");
  await button("根目录 /").click();
  await button("other").click();
  await use.click();
  assert.equal(await picker.innerText(),"WSL · Ubuntu · /other");
  await picker.click();
  await host.selectOption("wsl");
  await page.getByLabel("已保存的项目").selectOption({label:"已保存项目甲"});
  await use.click();
  assert.equal(await picker.innerText(),"WSL · Ubuntu · /srv");
  await picker.click();
  await host.selectOption("account-linux");
  const input = page.getByLabel("目录路径");
  await page.getByText("没有匹配的子目录").waitFor();
  assert.equal(await input.inputValue(), "/home/test");
  await button("根目录 /").click();
  await button("srv").click();
  await page.getByText("没有匹配的子目录").waitFor();
  assert.equal(await input.inputValue(), "/srv");
  await button("上一级").click();
  await button("srv").waitFor();
  await button("主目录").click();
  await use.click();
  assert.equal(await picker.innerText(), "Linux 账号 · /home/test");
  console.log("新建工作区盘符、盘根、跨端授权、模型隔离、拒绝与重试通过");
}, (path,req,res,state) => {
  if (path === "/api/jmux/capabilities") return {
    platform:"windows",protocolVersion:2,assetRevision:state.revision,bootId:"test",
    providers:{codex:{available:local,kinds:local?["codex","terminal"]:[]}},
    capabilities:{contractVersion:1,terminalWrite:local,taskRead:local,taskWrite:local,
      codexControl:local,taskModels:local,taskGoal:local,fileRead:local,remoteCodex:true},
  };
  if (path === "/api/providers/models") return {models:[{model:"local",efforts:["low"]}]};
  if (path === "/api/providers/fs/dir-suggestions") {
    const params = new URL(req.url,"http://localhost").searchParams;
    const root = roots.find(r=>r.id===(params.get("rootId") ?? "system"));
    return {data:{roots,rootId:root.id,drives:["C:\\","D:\\","E:\\"],home:root.path,current:root.path,
      parent:null,exact:true,directoryId:"local-id",entries:[],suggestions:[]}};
  }
  if (path === api) return {workspaces:workspaces.map(w=>({...w,label:w.host}))};
  if (!path.startsWith(api+"/")) return;
  const [id,action,kind] = path.slice(api.length+1).split("/");
  const root = workspaces.find(r=>r.id===id);
  if (action === "initial") {
    assert.equal(req.method,"POST");
    let data="";
    req.on("data",chunk=>data+=chunk);
    req.on("end",()=>{
      const body=JSON.parse(data);
      assert.equal(body.rootId,id);
      assert.equal(body.directoryId,id+"-id");
      assert.equal(body.expectedRoot,root.path);
      assert.equal(body.cli,"codex");
      assert(["files","skills"].includes(kind));
      if(kind==="files") assert.equal(body.directory,root.path);
      res.writeHead(200,{"content-type":"application/json"});
      res.end(JSON.stringify(kind==="skills"
        ? {skills:[{name:id+"-skill",id:id+"-id-skill"}]}
        : {entries:[{kind:"file",name:"示例.ts",path:"src/示例.ts"}]}));
    });
    return false;
  }
  if (action === "directories") {
    const params = new URL(req.url,"http://localhost").searchParams;
    if (root.account) {
      const windows = id === "account-win";
      const platform = windows ? "windows" : "linux";
      const home = windows ? "C:\\Users\\test" : "/home/test";
      if (params.get("view") === "drives")
        return {data:{rootId:id,platform,home,projects:id==="wsl"?[{label:"已保存项目甲",path:"/srv"}]:undefined,drives:windows ? ["C:\\","F:\\","X:\\"] : []}};
      assert.equal(params.get("rootId"), id);
      const prefix = params.get("prefix");
      const current = prefix === "~" ? home : prefix;
      assert((windows ? ["X:\\", "X:\\外部项目"] : [home, "/", "/srv", "/other"]).includes(current));
      const entries = current === "/" ? [{path:"/srv", name:"srv"}] : [];
      if (id==="wsl" && current==="/") entries.push({path:"/other",name:"other"});
      return {data:{rootId:id,home,current,parent:current === "/srv" ? "/" : null,
        directoryId:"account-id",platform,entries,suggestions:[],exact:true}};
    }
    assert.equal(params.get("rootId"),id);
    assert(root.available && root.writable);
    assert(["~",root.path].includes(params.get("prefix")));
    assert.equal(params.get("hidden"),"0");
    assert.equal(params.get("page"),"0");
    assert.equal(params.get("q"),"");
    return {data:{home:root.path,current:root.path,parent:null,directoryId:id+"-id",
      platform:id==="linux" && incorrect ? "windows" : root.platform,
      drives:root.platform==="windows"?["F:\\","G:\\","H:\\"]:undefined,
      entries:[],suggestions:[],exact:true,hasMore:false}};
  }
  if (action==="claude") return {available:id==="linux"};
  if (action==="models" && req.url.endsWith("?cli=claude")) return {models:[{value:"team/sonnet",displayName:"远程 Sonnet",efforts:["high"]}]};
  if (action==="models") return {models:[{model:"remote-"+id,efforts:["high"]}]};
  if (action==="start" && req.method==="POST") {
    let data="";
    req.on("data",chunk=>data+=chunk);
    req.on("end",()=>{
      posts.push(JSON.parse(data));
      if (posts.at(-1).cli === "claude") {
        res.writeHead(201,{"content-type":"application/json"});
        res.end(JSON.stringify({data:{id:"ssh-id",workspaceId:id,kind:"terminal"}}));
        return;
      }
      res.writeHead(posts.length===1?409:201,{"content-type":"application/json"});
      res.end(JSON.stringify(posts.length===1?{code:"WORKSPACE_CHANGED"}:{data:{id:"thread",workspaceId:id,kind:"remote"}}));
    });
    return false;
  }
});
