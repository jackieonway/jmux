// Isolated real app-server + local Responses fixture + real JMux + Chromium WebAuthn.
const { chromium } = require('playwright');
const { spawn, execFileSync } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs'), path = require('node:path'), os = require('node:os');
const http = require('node:http'), https = require('node:https'), net = require('node:net');
const wait = require('node:timers/promises').setTimeout;
const assert = require('node:assert/strict');
const home = fs.mkdtempSync(path.join(os.tmpdir(),'jmux-share-'));
const control = path.join(home,'.codex/app-server-control/app-server-control.sock');
fs.mkdirSync(path.dirname(control),{recursive:true});
const env = {HOME:home,CODEX_HOME:path.join(home,'.codex'),PATH:process.env.PATH,LANG:'C.UTF-8',
  HTTP_PROXY:'http://127.0.0.1:1',HTTPS_PROXY:'http://127.0.0.1:1',NO_PROXY:'localhost,127.0.0.1',
  TMUX_TMPDIR:home};
const bin=path.resolve(process.env.JMUX_TEST_BIN || 'target/debug/jmux');
const opts = {cwd:home,env,stdio:['ignore','pipe','pipe']};
const children=[], servers=[], streams=new Set();
function start(binary,args) {
  const child=spawn(binary,args,{...opts,stdio:'ignore'});children.push(child);return child;
}
function track(s) {streams.add(s);s.on('close',()=>streams.delete(s));s.on('error',()=>s.destroy());return s;}
async function listen(s, address=0){
  servers.push(s);s.on('connection',track);s.listen(address,'127.0.0.1');await once(s,'listening');return s.address().port;
}
async function free(){const s=net.createServer();const port=await listen(s);s.close();await once(s,'close');return port;}
async function until(f){for(let i=0;i<100;i++){if(await f())return;await wait(60);}throw Error('等待测试条件超时');}
let count=0,browser,ws,hold=false,approval=false;
async function main(){
  const port=await free();
  const modelPort=await listen(http.createServer(async(req,res)=>{
    let raw='';for await(const chunk of req)raw+=chunk; if(req.method!=='POST'||!req.url.startsWith('/v1/responses')){res.writeHead(404);res.end();return;}
    const n=++count;
    res.writeHead(200,{'Content-Type':'text/event-stream'});
    const send=(type,data)=>res.write(`event: ${type}\ndata: ${JSON.stringify({type,...data})}\n\n`);
    send('response.created',{response:{id:'resp_'+n,status:'in_progress',output:[]}});
    await wait(250);
    if(approval){
      approval=false;
      const tools=JSON.parse(raw).tools.map(t=>t.name);
      console.log('测试命令接口',tools.filter(t=>t?.includes('exec')||t?.includes('shell')));
      const name=tools.includes('exec_command')?'exec_command':'shell_command';
      const command='sh -c "printf jmux-approval-fixture"';
      const item={type:'function_call',id:'fc_fixture',call_id:'fixture_approval_call',name,arguments:JSON.stringify(name==='exec_command'?{cmd:command}:{command})};
      send('response.output_item.added',{output_index:0,item});send('response.output_item.done',{output_index:0,item});
      send('response.completed',{response:{id:'resp_'+n,status:'completed',output:[item]}});res.end();return;
    }
    const text='fixture-reply-'+n;
    const item={type:'message',id:'msg_'+n,role:'assistant',content:[{type:'output_text',text}]};
    send('response.output_item.added',{output_index:0,item:{...item,content:[]}});
    send('response.output_text.delta',{output_index:0,content_index:0,item_id:item.id,delta:text});
    if(hold)return; // remains in progress until the browser interrupts it
    send('response.output_item.done',{output_index:0,item});send('response.completed',{response:{id:'resp_'+n,status:'completed',output:[item]}});res.end();
  }));
  const skill=path.join(home,'.codex/skills/local-example');fs.mkdirSync(skill,{recursive:true});
  fs.writeFileSync(path.join(skill,'SKILL.md'),'---\nname: local-example\ndescription: isolated browser test\n---\nReply briefly.');
  start('codex' ,['app-server','--listen','unix://'+control,'-c','model_provider="localtest"','-c','model="gpt-5"','-c',`model_providers.localtest={name="localtest",base_url="http://127.0.0.1:${modelPort}/v1",wire_api="responses",requires_openai_auth=false}`,'-c','analytics.enabled=false','-c','check_for_update_on_startup=false']);
  await until(()=>fs.existsSync(control));
  const bridge=await listen(net.createServer(socket=>{const unix=track(net.connect(control));socket.pipe(unix).pipe(socket);socket.on('close',()=>unix.destroy());}));
  ws=new WebSocket('ws://127.0.0.1:'+bridge);await once(ws,'open');
  const events=[],pending=new Map();let seq=0;
  ws.onmessage=e=>{const v=JSON.parse(e.data);if(v.method){events.push(v);return;}pending.get(v.id)?.(v);pending.delete(v.id);};
  const call=(method,params)=>new Promise((ok,fail)=>{
    const id=++seq;const timer=setTimeout(()=>fail(Error(method+' timeout')),8000);
    pending.set(id,v=>{clearTimeout(timer);if(v.error)fail(Error(method+' failed'));else ok(v.result)});ws.send(JSON.stringify({id,method,params}));
  });
  await call('initialize',{clientInfo:{name:'probe',version:'1.0'},capabilities:{experimentalApi:true}});
  ws.send(JSON.stringify({method:'initialized'}));
  const {thread}=await call('thread/start',{cwd:home,approvalPolicy:'untrusted',sandbox:'read-only',ephemeral:false});
  const threadId=thread.id;
  const send=text=>call('turn/start',{threadId,input:[{type:'text',text}]});
  await send('fixture-first');await until(()=>events.some(e=>e.method==='turn/completed'));
  console.log('外端已创建测试线程并完成首轮');
  execFileSync('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-keyout','key','-out','cert','-days','1','-subj','/CN=jmux.test','-addext','subjectAltName=DNS:jmux.test'],opts);
  const proxy=https.createServer({cert:fs.readFileSync(path.join(home,'cert')),key:fs.readFileSync(path.join(home,'key'))},(req,res)=>{
    const up=http.request({host:'127.0.0.1',port,method:req.method,path:req.url,headers:{...req.headers,'x-forwarded-proto':'https'}},r=>{res.writeHead(r.statusCode,r.headers);r.pipe(res)});
    up.on('error',()=>res.destroy());req.pipe(up);
  });
  proxy.on('upgrade',(req,socket,head)=>{
    const up=track(net.connect(port,'127.0.0.1',()=>{
      up.write(`GET ${req.url} HTTP/1.1\r\n`+Object.entries(req.headers).map(([k,v])=>`${k}: ${v}\r\n`).join('')+'X-Forwarded-Proto: https\r\n\r\n');
      up.write(head);socket.pipe(up).pipe(socket);
    }));socket.on('close',()=>up.destroy());socket.on('error',()=>up.destroy());
  });
  const origin='https://jmux.test:'+await listen(proxy);
  Object.assign(env,{PUBLIC_ORIGIN:origin,RP_ID:'jmux.test',JMUX_TASK_WRITE:'1',JMUX_APPROVAL:'1',SERVER_PORT:String(port)});
  const code=execFileSync(bin,['pair'],opts).toString().match(/Pairing code: (\S+)/)[1];
  // Replace only the dedicated worker CLI with an inert raw PTY echo fixture. The
  // app-server was already started from the unchanged PATH above.
  const fixture=path.join(home,'fixture');fs.mkdirSync(fixture);
  fs.writeFileSync(path.join(fixture,'claude'), `#!/usr/bin/env python3
import os,tty,signal,sys
assert sys.argv[1:3]==['--permission-mode','plan']
signal.alarm(45)
tty.setraw(0)
with open('received','ab',buffering=0) as log:
    os.write(1,b'ready')
    while True:
        data=os.read(0,65536)
        if not data or data==b'!':break
        log.write(data)
        os.write(1,data)
`,{mode:0o700});
  const realPath=env.PATH;
  if(process.env.JMUX_STRESS){
    env.JMUX_TMUX_SOCKETS=JSON.stringify([{path:path.join(home,'claude.sock')}]);
    fs.writeFileSync(path.join(fixture,'tmux'),'#!/bin/sh\nprintf x >> "$HOME/tmux-count"\nexec /usr/bin/tmux "$@"\n',{mode:0o700});
  }
  env.PATH=fixture+':'+env.PATH;env.JMUX_TERMINAL_WRITE='1';env.JMUX_UPLOAD='1';
  const service=start(bin,['start']);await until(()=>fetch('http://127.0.0.1:'+port+'/health').then(r=>r.ok).catch(()=>false));
  browser=await chromium.launch({executablePath:chromium.executablePath(),args:['--host-resolver-rules=MAP jmux.test 127.0.0.1','--no-proxy-server']});
  const context=await browser.newContext({ignoreHTTPSErrors:true});const page=await context.newPage();page.setDefaultTimeout(8000);
  const cdp=await page.context().newCDPSession(page);await cdp.send('WebAuthn.enable');
  await cdp.send('WebAuthn.addVirtualAuthenticator',{options:{protocol:'ctap2',transport:'internal',hasResidentKey:true,hasUserVerification:true,isUserVerified:true,automaticPresenceSimulation:true}});
  page.on('response',r=>{if(r.status()>=400)console.log('HTTP',r.status(),new URL(r.url()).pathname.split('/')[2]);});
  page.on('pageerror',e=>console.log('页面异常',e.name));
  let leaked=false;
  page.on('request',req=>{if(req.url().split('#')[0].includes(code))leaked=true;});
  await page.goto(origin+'/#/pair?code='+encodeURIComponent(code));
  await page.locator('#pair-code').waitFor();
  assert.ok(!page.url().includes(code) && (await page.inputValue('#pair-code'))===code);
  await page.click('#pair-go');await page.locator('nav').waitFor();assert.ok(!leaked);
  console.log('Chromium',browser.version());
  if(process.env.JMUX_STRESS)await require('./discovery.cjs')({page,home,env,service,listen,origin,until,realPath});
  await page.goto(origin+'/#/codex-task/'+threadId);
  await page.locator('#history').getByText('fixture-first',{exact:true}).waitFor();
  await page.locator('[role=status]:text-is("Live")').waitFor();
  const version=execFileSync(bin,['version'],opts).toString().trim();
  assert.equal(await page.textContent('.brand small'),version);
  await page.evaluate(async version=>{
    if((await (await fetch('/health')).json()).version!==version||!(await (await fetch('/sw.js')).text()).includes(`VERSION = '${version}'`))throw Error('version mismatch');
    const manifest=await (await fetch('/manifest.webmanifest')).json();
    for(const icon of [...manifest.icons,{src:'/apple-touch-icon.png',sizes:'180x180',type:'image/png'}]){
      const r=await fetch(icon.src);if(!r.headers.get('content-type').startsWith(icon.type))throw Error('icon MIME');
      if(icon.type==='image/png'){const img=await createImageBitmap(await r.blob());if(`${img.width}x${img.height}`!==icon.sizes)throw Error('icon size');img.close();}
    }
  },version);
  fs.writeFileSync(path.join(home,'fixture.txt'),'example');
  await page.locator('details summary').first().click();await page.getByText('fixture.txt',{exact:true}).click();
  assert.equal(await page.inputValue('#msg'),'@fixture.txt ');await page.fill('#msg','');
  console.log('虚拟 Passkey、历史与任务订阅通过');
  hold=true;const second=await send('fixture-second');await page.locator('#history').getByText('fixture-reply-2',{exact:true}).waitFor();
  await page.fill('#msg','fixture-steer');
  const post=async (button,suffix)=>{
    const [r]=await Promise.all([page.waitForResponse(r=>r.url().endsWith('/'+suffix)),page.click(button)]);assert.equal(r.status(),204,suffix+' '+r.status());
  };
  await post('#send','messages');await page.locator('[role=status]:text-is("Live")').waitFor();
  const running=await call('thread/turns/list',{threadId,limit:1,sortDirection:'desc',itemsView:'notLoaded'});
  assert.equal(running.data[0].id,second.turn.id);assert.equal(running.data[0].status,'inProgress');
  ws.close();await wait(150);page.once('dialog',d=>d.accept());await post('#interrupt','interrupt');
  await page.locator('#s:text-is("Stopped")').waitFor();
  console.log('外端新轮、实时更新、浏览器追问、原端断开和定向中断通过');
  hold=false;await page.fill('#msg','fixture-third');await post('#send','messages');
  await page.locator('#history').getByText('fixture-third',{exact:true}).waitFor();
  await page.locator("[role=status]:text-is(\"Live\")").waitFor();
  await page.locator("h3 + .meta:text-is(\"idle\")").waitFor();
  assert.ok(page.url().endsWith('/'+threadId));console.log('浏览器在原线程继续发送成功');
  const png=await page.evaluate(()=>document.createElement('canvas').toDataURL().split(',')[1]);
  await page.locator('input[type=file]').setInputFiles({name:'one.png',mimeType:'image/png',buffer:Buffer.from(png,'base64')});
  await post('#send','messages');
  const buckets=fs.readdirSync(path.join(home,'.jmux/uploads'));assert.equal(buckets.length,1);
  await page.locator('#history img').last().scrollIntoViewIfNeeded({timeout:8000});
  await page.waitForFunction(()=>document.querySelector('#history img')?.naturalWidth===300,null,{timeout:8000});
  console.log('浏览器纯图发送、隔离暂存及历史回显通过');
  await page.locator('h3 + .meta:text-is("idle")').waitFor();
  await page.getByText('Model and skills',{exact:true}).click();
  await page.getByRole('checkbox',{name:/local-example/}).check();
  await page.waitForFunction(()=>document.querySelector('select[aria-label="Model"]').options.length>1);
  fs.renameSync(skill,home+'/removed');await page.fill('#msg','draft-retained');
  const [invalid]=await Promise.all([page.waitForResponse(r=>r.url().endsWith('/messages')),page.click('#send')]);
  assert.equal(invalid.status(),400);await page.waitForSelector('#send:enabled');assert.equal(await page.inputValue('#msg'),'draft-retained');
  fs.renameSync(home+'/removed',skill);await page.fill('#msg','');
  await post('#send','messages');console.log('真实目录、模型列表与纯技能提交通过');
  await page.locator('h3 + .meta:text-is("idle")').waitFor();await page.locator('#send:enabled').waitFor();
  approval=true;await page.fill('#msg','approval-test');await post('#send','messages');
  const deny=page.getByRole('button',{name:'cancel',exact:true});await deny.waitFor();
  const [denied]=await Promise.all([page.waitForResponse(r=>r.url().includes('/prompts/')),deny.click()]);
  assert.equal(denied.status(),204);await deny.waitFor({state:'hidden'});
  await page.locator('h3 + .meta:text-is("idle")').waitFor();
  console.log('真实 App Server 审批取消、卡片回收与任务回闲通过');
  await page.goto(origin+'/#/new');await page.fill('#name','isolated');await page.fill('#cwd','~');await page.fill('#cli','claude');await page.click('#go');
  await page.getByText('Connected',{exact:true}).waitFor();
  for(const [width,height] of [[320,640],[375,720],[390,844],[430,900],[768,1024],[844,390]]){
    await page.setViewportSize({width,height});await wait(90);
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'终端横溢 '+width);
  }
  const target=page.url();assert.match(target,/#\/dedicated\/[a-f0-9-]+$/);
  const file=path.join(home,'received');await until(()=>fs.existsSync(file));
  await page.keyboard.type('a');await page.getByRole('button',{name:'Tab',exact:true}).click();
  await page.getByRole('button',{name:'Ctrl+C',exact:true}).click();
  await until(()=>fs.readFileSync(file,'utf8')==='a\t\x03');
  page.once('dialog',d=>d.accept('独立别名'));await page.getByText('Rename',{exact:true}).click();await page.getByText('Renamed',{exact:true}).waitFor();
  const rival=await page.context().newPage();
  await rival.goto(target);await rival.getByText(/Disconnected or busy/).waitFor({timeout:5000});await rival.close();
  const exited=once(service,'exit');service.kill('SIGKILL');await exited;
  start(bin,['start']);await until(()=>fetch('http://127.0.0.1:'+port+'/health').then(r=>r.ok).catch(()=>false));
  await page.goto(origin+'/#/list');await page.getByText('独立别名',{exact:true}).waitFor();
  await page.goto(target);await page.getByText('Connected',{exact:true}).waitFor();
  await page.keyboard.type('b');await until(()=>fs.readFileSync(file,'utf8')==='a\t\x03b');
  await page.keyboard.insertText('中文');
  await until(()=>fs.readFileSync(file,'utf8').endsWith('中文'));
  await page.goto(origin+'/#/new');await page.fill('#name','other');await page.fill('#cwd','~');await page.fill('#cli','claude');await page.click('#go');
  await page.getByText('Connected',{exact:true}).waitFor();
  page.once('dialog',d=>d.accept());await page.getByText('End session',{exact:true}).click();
  await until(()=>fs.readdirSync(path.join(home,'.jmux/pty')).length===1);
  await page.goto(target);await page.getByText('Connected',{exact:true}).waitFor();
  await page.keyboard.type('!');await until(()=>!fs.readdirSync(path.join(home,'.jmux/pty')).length);
  if(process.env.JMUX_STRESS){
    let received=false;
    const port=await listen(http.createServer(async(req,res)=>{
      let raw='';for await(const chunk of req)raw+=chunk;
      if(!req.url.startsWith('/v1/messages')||!raw.includes('dedicated-input')){res.writeHead(404);res.end();return;}
      received=true;require('./claude-response.cjs')(res,JSON.parse(raw));
    }));
    // Isolated one-shot adapter: read one line on the real PTY and pass it as
    // the prompt to the real CLI. This does not test the interactive CLI TUI.
    fs.writeFileSync(path.join(fixture,'claude'),`#!/bin/sh
export PATH="\${PATH#*:}" CLAUDE_CONFIG_DIR="$HOME/.claude" CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1
export ANTHROPIC_API_KEY=local-fixture-only ANTHROPIC_BASE_URL=http://127.0.0.1:${port}
IFS= read -r line || exit 1
exec timeout 20s claude "$@" --bare --strict-mcp-config --tools '' --model claude-sonnet-4-5 -p -- "$line"
`);
    await page.setViewportSize({width:900,height:840});
    await page.goto(origin+'/#/new');await page.fill('#name','real');await page.fill('#cwd','~');await page.fill('#cli','claude');await page.click('#go');
    await page.getByText('Connected',{exact:true}).waitFor();
    await page.keyboard.type('dedicated-input');await page.keyboard.press('Enter');
    await until(()=>received);
    await page.waitForFunction(()=>document.querySelector('.xterm-rows')?.textContent.includes('local-reply'),null,{timeout:6000});
    await until(()=>!fs.readdirSync(path.join(home,'.jmux/pty')).length);
    console.log('专用 PTY 单行适配器与真实 Claude CLI 输入和输出通过');
  }
  let pushes=0;page.on('request',r=>{if(r.url().includes('/push/'))pushes++});
  await page.goto(origin+'/#/settings');await page.getByText('Delivery disabled. Preferences only.').waitFor();
  await page.click('#save-prefs');await page.getByText('Saved locally. No notification sent.').waitFor();assert.equal(pushes,0);
  page.once('dialog',d=>d.accept());await page.click('[data-device]');await page.locator('#pair-code').waitFor();
  assert.equal(await page.locator('[data-device]').count(),0);console.log('偏好零派发及真实测试设备撤销通过');
  console.log('专用 PTY 字节、快捷键、断开重连和退出回收通过');
}
main().catch(e=>{console.error(e.message.split('\n')[0],e.stack.split('\n').filter(x=>x.includes('shared.cjs:')).map(l=>l.match(/shared.cjs:\d+/)?.[0]));process.exitCode=1;}).finally(async()=>{
  await browser?.close();ws?.close();for(const s of streams)s.destroy();for(const s of servers)s.close();
  await Promise.all(children.map(async c=>{if(c.exitCode===null && !c.signalCode){const done=once(c,'exit');c.kill();const t=setTimeout(()=>c.kill('SIGKILL'),2500);await done;clearTimeout(t);}}));
  fs.rmSync(home,{recursive:true,force:true});
});
