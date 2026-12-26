import assert from "node:assert/strict";
import fs from "node:fs";
import {run} from "./server.mjs";
const seen = [];
await run(async ({browser,base}) => {
  const p = await browser.newPage({locale:"zh-CN",viewport:{width:390,height:844},hasTouch:true}); p.setDefaultTimeout(5000);
  await p.routeWebSocket("**/ws", ws => {ws.onMessage(() => ws.send(JSON.stringify({kind:"task.snapshot",revision:1,threadId:"one"}))); ws.send(JSON.stringify({type:"server_hello",protocolVersion:2,bootId:"demo"}));});
  if(process.env.JMUX_TEST_PDF) {
    p.on('pageerror',e=>console.log('预览异常',e.name,e.message.slice(0,128)));
    p.on('console',m=>{if(m.type()==='error')console.log(m.text().slice(0,135))});
    if(process.env.JMUX_TEST_LEGACY) await p.addInitScript(()=>{
      delete Promise.withResolvers;
      delete Promise.try;
      delete globalThis.Worker;
      delete Map.prototype.getOrInsertComputed;
      delete Map.prototype.getOrInsert;
      delete Uint8Array.prototype.toHex;
    });
  }
  await p.goto(base+"/#/codex-task/one"); await p.locator("[data-phase=live]").waitFor();
  await p.getByRole("button",{name:"登录续期与设备会话管理方案"}).click();
  const dialog = p.getByRole("dialog",{name:"文档预览"});
  await dialog.getByRole("heading",{name:"文档标题"}).waitFor();
  assert.equal(seen[0].path,"/home/demo/sibling/docs/design.md"); assert.equal(seen[0].expectedRoot,"/home/demo/project"); assert.equal(seen[0].attachment,"v");
  await dialog.getByRole("button",{name:"相关文档"}).click(); await dialog.getByText("第二篇内容").waitFor(); assert.equal(seen[1].path,"/home/demo/sibling/docs/other.md");
  await dialog.getByRole("button",{name:"关闭"}).click(); assert.equal(await dialog.count(),0);
  await p.getByRole('button',{name:'安装包链接'}).click();
  await dialog.getByText('20.28 MiB').waitFor();
  await dialog.getByRole('button',{name:'下载',exact:true}).waitFor();
  await dialog.getByRole('button',{name:'校验下载'}).waitFor();
  await dialog.getByRole('button',{name:'关闭'}).click();
  await p.getByRole('button',{name:'交互原型'}).click();
  const frame=dialog.frameLocator('iframe');
  await frame.getByText('切换').click();
  await frame.getByText('已切换').waitFor();
  await dialog.getByRole('button',{name:'全屏预览'}).click();
  const bounds=await dialog.locator('iframe').boundingBox();
  assert(bounds.width>=380 && bounds.height>720,JSON.stringify(bounds));
  await dialog.getByRole('button',{name:'退出全屏'}).click();
  await dialog.getByRole('button',{name:'关闭'}).click();
  if(process.env.JMUX_TEST_PDF){
    await p.getByRole('button',{name:'评审 PDF'}).click();
    const count=Number((await dialog.locator('.rich-preview .file-actions span').innerText({timeout:12000})).split('/')[1]);
    assert(Number.isInteger(count) && count>0);
    for(let i=1;i<=count;i++){
      if(i>1)await dialog.getByRole('button',{name:'下一页'}).click();
      const canvas=dialog.locator(`canvas[data-rendered="${i}"]`);
      try{await canvas.waitFor({timeout:15000});} catch(e){console.log(await dialog.innerText());throw e;}
      assert(await canvas.evaluate(el=>el.getContext('2d').getImageData(0,0,el.width,el.height).data.some((n,i)=>i%4!==3&&n<180)));
    }
    await dialog.getByRole('button',{name:'关闭'}).click();
    console.log('评审 PDF 逐页渲染完成',count,process.env.JMUX_TEST_LEGACY?'兼容模式':'标准模式');
  }
  await p.getByRole("button",{name:"缺失文档"}).click(); await p.getByRole("alert").getByText(/无法打开文档/).waitFor();
  console.log("手机文档链接、Markdown 预览、相对链接与读取失败提示通过");
}, (path,req,res,state) => {
  if(path.endsWith("capabilities")) return {protocolVersion:2,assetRevision:state.revision,bootId:"demo",capabilities:{taskWrite:true}};
  if(path.endsWith("/one")) return {id:"one",cwd:"/home/demo/project",revision:1,attachment:"v",status:"idle",activeTurnId:null,lastStoredTurnId:"turn",actions:["send"],prompts:[],messages:[{id:"m",turnId:"turn",type:"agentMessage",text:"[登录续期与设备会话管理方案](/home/demo/sibling/docs/design.md:12)\n\n[安装包链接](/home/demo/releases/output.apk)\n\n[交互原型](./index.html)\n\n[评审 PDF](./review.pdf)\n\n[缺失文档](./missing.md)"}]};
  if(path.endsWith("/file")) {let data=""; req.on("data",x=>data+=x); req.on("end",()=>{const body=JSON.parse(data); seen.push(body); res.setHeader("Content-Type","application/json"); if(body.path.endsWith('.pdf')){res.setHeader('Content-Type','application/pdf');res.setHeader('X-JMux-Download-Size',fs.statSync(process.env.JMUX_TEST_PDF).size);return res.end(fs.readFileSync(process.env.JMUX_TEST_PDF));}
  if(body.path.endsWith('.apk')){res.setHeader('x-jmux-download-size','21261895');return res.end(JSON.stringify({previewUnavailable:true}));}
  if(body.path.endsWith('.html'))return res.end(JSON.stringify({content:`<button onclick="history.replaceState(null,'','#page');this.textContent='已切换'">切换</button>`}));
  if(body.path.endsWith("missing.md")){res.statusCode=404; return res.end("{}");} res.end(JSON.stringify({content:body.path.endsWith("design.md")?"# 文档标题\n\n[相关文档](other.md)":"第二篇内容"}));}); return false;}
  if(path.endsWith("/goal")) return {goal:null};
  if(path.endsWith("/models")) return {models:[]};
  if(path.endsWith("/release")) return {};
});
