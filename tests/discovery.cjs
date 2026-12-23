// Run inside the isolated shared browser harness; the only CLI model endpoint is loopback.
const fs=require('node:fs'),path=require('node:path'),http=require('node:http');
const {execFileSync}=require('node:child_process');
const wait=require('node:timers/promises').setTimeout,assert=require('node:assert/strict');
module.exports=async({page,home,env,service,listen,origin,until,realPath})=>{
  const sock=path.join(home,'claude.sock');let pending;
  const port=await listen(http.createServer(async(req,res)=>{
    let raw='';for await(const b of req)raw+=b;
    if(req.url.startsWith('/v1/messages')&&raw.includes('probe-prior')&&!raw.includes('probe-mobile'))return require('./claude-response.cjs')(res,JSON.parse(raw));
    if(!req.url.startsWith('/v1/messages')||!raw.includes('probe-mobile')){res.writeHead(404);res.end();return;}
    if(!pending)pending=res;
  }));
  const opts={cwd:home,env:{HOME:home,PATH:realPath,CLAUDE_CONFIG_DIR:home+'/.claude',
    LANG:env.LANG,ANTHROPIC_API_KEY:'local-fixture-only',CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1',DISABLE_AUTOUPDATER:'1',
    HTTP_PROXY:env.HTTP_PROXY,HTTPS_PROXY:env.HTTPS_PROXY,NO_PROXY:env.NO_PROXY,ANTHROPIC_BASE_URL:`http://127.0.0.1:${port}`}};
  const tmux=(...args)=>execFileSync('/usr/bin/tmux',['-S',sock,'-f','/dev/null',...args],{...opts,stdio:['ignore','pipe','ignore']}).toString();
  const flags=['--bare','--strict-mcp-config','--tools','','--model','claude-sonnet-4-5','--output-format','stream-json','--verbose'];
  const {stdout}=await require('node:util').promisify(require('node:child_process').execFile)('claude',[...flags,'-p','probe-prior'],{...opts,timeout:20000});
  const session=stdout.trim().split('\n').map(line=>JSON.parse(line)).find(v=>v.type==='result')?.session_id;
  assert.ok(session);
  tmux('new-session','-d','-s','isolated','claude',...flags,'--include-partial-messages','--resume',session,'-p','probe-mobile');
  try{
    await until(()=>!!pending);
    await page.goto(origin+'/#/settings');await page.locator('#save-prefs').waitFor();await wait(800);
    const pid=service.pid,proc=`/proc/${pid}/`,log=path.join(home,'tmux-count');
    const sample=()=>{
      const text=f=>fs.readFileSync(proc+f,'utf8');const stat=text('stat').split(' ');
      return {fds:fs.readdirSync(proc+'fd').length,children:fs.readdirSync(proc+'task').flatMap(t=>{try{return text(`task/${t}/children`).trim().split(/\s+/).filter(Boolean)}catch{return []}}).length,
        rssKB: Number(text('status').match(/VmRSS:\s+(\d+)/)[1]),ticks:Number(stat[13])+Number(stat[14]),tmux:fs.existsSync(log)?fs.statSync(log).size:0};
    };
    const connections=async n=>page.evaluate(async n=>{
      window.probes=[];
      for(let i=0;i<n;i++)await new Promise((ok,fail)=>{
        const socket=new WebSocket(`wss://${location.host}/ws`);window.probes.push(socket);
        const timer=setTimeout(()=>fail(Error('snapshot timeout')),5000);
        socket.onmessage=({data})=>{const m=JSON.parse(data);
          if(m.type==='server_hello')socket.send(JSON.stringify({type:'discovery.subscribe',protocolVersion:1,lanes:['external']}));
          if(m.kind==='discovery.snapshot'){
            clearTimeout(timer);if(!m.rows.some(r=>r.provider==='claude'))fail(Error('missing Claude'));else ok();
          }
        };
      });
    },n);
    const close=()=>page.evaluate(()=>Promise.all(window.probes.map(s=>new Promise(ok=>{s.onclose=ok;s.close();}))));
    const before=sample(),hz=Number(execFileSync('getconf',['CLK_TCK']));
    for(const n of [0,1,4]){
      if(n===4)for(let i=1;i<=3;i++)tmux('new-session','-d','-s','other'+i,'sleep 90');
      await connections(n);const a=sample(),start=Date.now();
      const ms=await page.evaluate(async()=>{const times=[];for(let i=0;i<10;i++){const start=performance.now();await (await fetch('/health')).json();times.push(performance.now()-start);await new Promise(r=>setTimeout(r,110));}return times.sort((a,b)=>a-b)[9];});
      const b=sample();console.log('订阅数',n,'CPU%',((b.ticks-a.ticks)*100000/hz/(Date.now()-start)).toFixed(1),'RSS KiB',b.rssKB,'健康请求最大毫秒',ms.toFixed(1),'tmux 调用',b.tmux-a.tmux);
      await close();await wait(700);
      if(n===4)for(let i=1;i<=3;i++)tmux('kill-session','-t','=other'+i);
    }
    const latency=[];
    for(let i=0;i<100;i++){const start=performance.now();await connections(1);latency.push(performance.now()-start);await close();}
    await wait(5500);const after=sample();assert.equal(after.children,0);assert.ok(after.fds<=before.fds+1);
    console.log('100 次发现订阅重连 p95 毫秒',latency.sort((a,b)=>a-b)[94].toFixed(1),'FD',before.fds,after.fds,'子进程',before.children,after.children);
    await wait(900);assert.equal(sample().tmux,after.tmux);
    await page.goto(origin+'/#/list');await page.locator('[data-open]').first().click();
    await page.getByText('Read-only snapshot',{exact:true}).waitFor();assert.equal(await page.locator('#send').count(),0);
    await page.locator('#transcript').filter({hasText:'probe-prior'}).waitFor();
    await page.click('#term');await page.locator('#screen').waitFor();
    pending.writeHead(200,{'Content-Type':'text/event-stream'});
    const send=(type,data)=>pending.write(`event: ${type}\ndata: ${JSON.stringify({type,...data})}\n\n`);
    send('message_start',{message:{role:'assistant',id:'msg_local',type:'message',model:'claude-sonnet-4-5',usage:{input_tokens:5,output_tokens:1},content:[],stop_reason:null}});
    send('content_block_start',{index:0,content_block:{type:'text',text:''}});
    send('content_block_delta',{index:0,delta:{type:'text_delta',text:'CLIVE42'}});
    await page.waitForFunction(()=>document.querySelector('#screen')?.textContent.replace(/\s/g,'').includes('CLIVE42'),null,{timeout:6000});
    assert.equal(tmux('list-sessions','-F','#{session_name}').trim(),'isolated');
    console.log('真实 Claude CLI 隔离 tmux、恢复历史和浏览器流式只读镜像通过');
  }finally{try{tmux('kill-server')}finally{pending?.destroy();}}
};
