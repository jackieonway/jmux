// Isolated CLI + loopback Messages server. Never reuse the user's configuration or tokens.
const fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {execFileSync,spawn}=require('node:child_process');
const {once}=require('node:events');
const assert=require('node:assert/strict');
const home=fs.mkdtempSync(path.join(os.tmpdir(),'jmux-claude-'));
const env={HOME:home,PATH:process.env.PATH,CLAUDE_CONFIG_DIR:path.join(home,'.claude'),
  CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1',DISABLE_AUTOUPDATER:'1',ANTHROPIC_API_KEY:'local-fixture-only',
  HTTPS_PROXY:'http://127.0.0.1:1',HTTP_PROXY:'http://127.0.0.1:1',NO_PROXY:'127.0.0.1,localhost'};
const options={env,cwd:home,encoding:'utf8'};
const flags=['--bare','--strict-mcp-config','--tools','','--model','claude-sonnet-4-5','--verbose','--output-format','stream-json','-p'];
let seenPrior=false;
const server=require('node:http').createServer(async(req,res)=>{
  let raw='';for await(const piece of req)raw+=piece;
  if(!req.url.startsWith('/v1/messages')){res.writeHead(404);res.end();return;}
  const body=JSON.parse(raw);
  if(JSON.stringify(body.messages).includes('synthetic-second')) seenPrior=JSON.stringify(body.messages).includes('synthetic-first');
  require('./claude-response.cjs')(res,body);
});
async function turn(args){
  const proc=spawn('claude',[...flags,...args],{...options,stdio:['ignore','pipe','ignore'],timeout:20000});
  let lines='';proc.stdout.on('data',chunk=>lines+=chunk);
  const [status]=await once(proc,'exit');assert.equal(status,0);
  const rows=lines.trim().split('\n').map(l=>JSON.parse(l));const result=rows.find(e=>e.type==='result');
  assert.equal(result?.result,'local-reply');assert.ok(result.session_id);return result.session_id;
}
async function main(){
  server.listen(0,'127.0.0.1');await once(server,'listening');
  env.ANTHROPIC_BASE_URL='http://127.0.0.1:'+server.address().port;
  console.log(execFileSync('claude',['--version'],options).trim());
  const help=execFileSync('claude',['--help'],options);
  for(const flag of ['--resume','--fork-session','--input-format','--output-format','--bg','--remote-control']) assert.ok(help.includes(flag),flag);
  assert.match(execFileSync('claude',['attach','--help'],options),/background session/);
  console.log('检测到后台终端附着、历史恢复与流式接口，尚无双端原生写入证据');
  const id=await turn(['synthetic-first']);
  const resumed=await turn(['--resume',id,'synthetic-second']);
  assert.equal(id,resumed);assert.ok(seenPrior);console.log('两次独立进程：恢复同一会话 ID，模型桩收到前一轮历史');
}
main().catch(e=>{console.error('探测未通过',e.code||e.name,e.stack.split('\n').filter(l=>l.includes('claude-probe.cjs:')).map(l=>l.match(/claude-probe.cjs:\d+/)?.[0]));process.exitCode=1;}).finally(()=>{server.closeAllConnections();server.close();fs.rmSync(home,{recursive:true,force:true});});
