import assert from "node:assert/strict";
import { run } from "./server.mjs";
const root = "/home/demo/workspace/github/very-long-shared-directory";
const tasks = ["甲组/client", "乙组/client", "中文项目名称特别长时也要显示最后一个字"].map((path,i)=>({
  id: "id"+i, cwd: root+"/"+path, projectId:"project-"+i,
  title:"整理项目资料 "+i, status:"idle",
}));
await run(async ({browser,base})=>{
  const p=await browser.newPage({locale:"zh-CN",viewport:{width:320,height:740},hasTouch:true});
  await p.goto(base+"/#/codex");
  await p.locator(".project-name").last().waitFor();
  const labels=await p.locator(".project-name").allTextContents();
  assert.deepEqual(labels, ["甲组/client","乙组/client","中文项目名称特别长时也要显示最后一个字"]);
  for(const width of [320,390,768]){
    await p.setViewportSize({width,height:844});
    assert(await p.locator(".project-name").evaluateAll(rows=>rows.every(row=>row.scrollWidth<=row.clientWidth && row.scrollHeight<=row.clientHeight)));
    assert(await p.locator(".project-heading").evaluateAll(rows=>rows.every((row, i)=>{
      const title = row.querySelector(".project-name").getBoundingClientRect();
      const source = row.querySelector(".project-host").getBoundingClientRect();
      const heading = row.getBoundingClientRect();
      return source.top >= title.bottom && (!i || heading.top - rows[i - 1].getBoundingClientRect().bottom >= 8);
    })));
    assert(await p.locator(".project-location").evaluateAll(rows=>rows.every(row=>getComputedStyle(row).direction==="rtl")));
    assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    if(width===390 && process.env.JMUX_PROJECT_PREVIEW) await p.screenshot({path:process.env.JMUX_PROJECT_PREVIEW});
  }
  console.log("长路径、同名项目、中文换行和三个视口通过");
},path=>{
  if(path.endsWith("/codex-tasks"))return {tasks};
  if(path.endsWith("/catalog"))return {tasks:[]};
});
