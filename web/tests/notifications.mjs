import assert from "node:assert/strict";
import {run} from "./server.mjs";
await run(async ({browser,base}) => {
 const p=await browser.newPage({locale:"zh-CN"}); p.setDefaultTimeout(5000);
 await p.addInitScript(() => {
   window.sentNotice=[];
   class FakeNotification {static permission="default"; static async requestPermission(){this.permission="granted";return "granted";}}
   Object.defineProperty(window,"Notification",{value:FakeNotification});
   Object.defineProperty(navigator.serviceWorker,"ready",{value:Promise.resolve({showNotification:async (title, options) => window.sentNotice.push({title,options})})});
 });
 await p.goto(base+"/#/settings");
 await p.getByRole("button",{name:"启用并测试本机通知"}).click();
 await p.getByText("测试通知已发出").waitFor();
 assert.equal(await p.evaluate(() => window.sentNotice.length),1);
 assert.match(await p.locator("main").innerText(),/后台推送尚不可用/);
 console.log("用户授权、本机测试通知及后台推送状态提示通过");
}, (path,req,res,state) => {
 if(path.endsWith("capabilities"))return {bootId:"demo",assetRevision:state.revision,protocolVersion:2,capabilities:{preferences:true}};
 if(path.endsWith("/devices"))return {devices:[{id:"self",deviceName:"test",lastUsedAt:0}]};
 if(path.endsWith("/user"))return {credentialId:"self"};
 if(path.endsWith("notification-preferences"))return {preferences:{events:{stop:false}},delivery:{enabled:false}};
 if(path.endsWith("claude-quota"))return {claude:{capture:"off"}};
});
