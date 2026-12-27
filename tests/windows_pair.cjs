// 仅接受本机隔离测试入口，配对信息从 stdin 读取。
const { chromium } = require(process.env.JMUX_TEST_PLAYWRIGHT || "playwright");
const [origin, code] = JSON.parse(require("fs").readFileSync(0,"utf8"));
if(new URL(origin).hostname!=="localhost") throw Error();
(async()=>{
  const browser=await chromium.launch({channel:"chrome",headless:true});
  try{
    const p=await browser.newPage({locale:"zh-CN",ignoreHTTPSErrors:true});
    const dev=await p.context().newCDPSession(p);
    await dev.send("WebAuthn.enable");
    await dev.send("WebAuthn.addVirtualAuthenticator",{options:{protocol:"ctap2",transport:"internal",
      hasResidentKey:true, hasUserVerification:true,isUserVerified:true,automaticPresenceSimulation:true}});
    await p.goto(origin+"/#/pair?code="+encodeURIComponent(code));
    await p.locator("#pair-go").click({timeout:8000});
    await p.locator("nav").waitFor({timeout:8000});
  } finally {await browser.close()}
})().catch(()=>process.exitCode=1);
