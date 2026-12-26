import assert from 'node:assert/strict';
import { run } from './server.mjs';

const cwd = '/home/demo/' + 'workspace/'.repeat(8) + 'app';
const pane = { id: 'pane', provider: 'codex', title: '桌面窗口', projectPath: cwd,
  generation: { pid: 42, startedAtMs: 123 }, tmux: { paneId: '%4' }, transcript: 'unavailable' };
const bound = { id:'matched', provider:'codex', title:'会话绑定终端', cwd, codexThreadId:'task' };
const owned = { id: 'owned', provider: 'codex', title: '移动端进程', cwd };
let state = 'both', creation;
await run(async ({ browser, base }) => {
  const p = await browser.newPage({ locale: 'zh-CN', hasTouch: true, viewport: { width: 360, height: 780 } });
  p.setDefaultTimeout(3500);
  const frames = [];
  await p.routeWebSocket('**/ws', ws => {
    ws.onMessage(() => ws.send(JSON.stringify({ kind: 'task.snapshot', revision: 1, threadId: 'task' })));
    ws.send(JSON.stringify({ type: 'server_hello', protocolVersion: 2, bootId: 'demo' }));
  });
  await p.routeWebSocket('**/shell', ws => ws.onMessage(raw => {
    const msg = JSON.parse(raw);
    frames.push(msg);
    if (msg.type === 'init') ws.send(JSON.stringify({ type: 'ready', shellProtocolVersion: msg.shellProtocolVersion, sessionId: msg.sessionId ?? '%4' }));
  }));
  const btn = name => p.getByRole('button', { name });
  const open = async () => {
    await p.locator('[data-phase=live]').waitFor();
    await btn('打开终端').tap();
  };
  await p.goto(base + '/#/list');
  await p.getByText('移动端进程', {exact:true}).waitFor();
  assert.equal(await p.getByText('会话绑定终端', {exact:true}).count(), 0);
  await btn(/桌面窗口/).tap();
  await p.locator('.terminal-pane').getByText(/已连接/).waitFor();
  assert.equal(await btn(/^对话$/).count(), 0);
  assert.equal(frames[0].mode, 'typed-attach');
  assert.deepEqual(frames[0].generation, pane.generation);
  assert.deepEqual(frames[0].tmux, pane.tmux);
  await p.goto(base + '/#/session/pane');
  await p.locator('.terminal-pane .xterm').waitFor();
  await p.goto(base + '/#/codex');
  await btn('打开终端').tap();
  await btn(/桌面窗口/).waitFor();
  await btn('关闭').tap();
  await p.locator('dialog').waitFor({ state: 'hidden' });
  await p.goto(base + '/#/codex-task/task');
  await open();
  await btn('Tab').waitFor();
  assert.equal(await p.locator('dialog').count(),0);
  assert.equal(frames.filter(f=>f.mode==='dedicated').at(-1).sessionId,'matched');
  assert.equal(creation,undefined);
  await btn('返回').tap();
  await p.locator('[data-phase=live]').waitFor();
  state='mismatch';
  await open();
  await p.getByText(/无法连接当前会话/).waitFor();
  assert.equal(await p.locator('dialog').count(),0);
  state = 'readonly';
  await p.reload();
  await open();
  await p.getByText(/未启用终端控制/).waitFor();
  assert.equal(await btn('新建独立 Codex 终端').count(), 0);
  console.log('Codex 窗格与任务终端直达、错误绑定拦截、返回和只读限制通过');
}, (path, req, res, server) => {
  if (path.endsWith('/capabilities')) return { bootId: 'demo', protocolVersion: 2, assetRevision: server.revision, capabilities: { terminalWrite: state !== 'readonly' } };
  if (path.endsWith('/task/terminal')) {
    assert.equal(req.method,'POST');
    const chunks=[]; req.on('data',b=>chunks.push(b)); req.on('end',()=>{
      const data=JSON.parse(Buffer.concat(chunks));
      assert.equal(data.attachment,'v'); assert.equal(data.expectedRoot,cwd);
      res.end(JSON.stringify({id:'matched',threadId:state==='mismatch'?'other':'task'}));
    });return false;
  }
  if (path.endsWith('/sessions')) {
    if (state === 'no-tmux') { res.statusCode = 503; return {}; }
    return { sessions: state === 'both' ? [pane] : [] };
  }
  if (path.endsWith('/pane/detail')) return { session: pane, messages: [] };
  if (path.endsWith('/task')) return { id: 'task', cwd, revision: 1, attachment: 'v', status: 'idle', activeTurnId: null, lastStoredTurnId: 't', actions: [], prompts: [], messages: [] };
  if (path.endsWith('/dedicated')) {
    assert.notEqual(state, 'readonly');
    if (req.method === 'POST') {
      const chunks = [];
      req.on('data', b => chunks.push(b));
      req.on('end', () => {
        creation = JSON.parse(Buffer.concat(chunks));
        res.statusCode = 201;
        res.end(JSON.stringify({ data: { id: 'created' } }));
      });
      return false;
    }
    return { sessions: state === 'empty' ? [] : [owned, bound] };
  }
  if (path.endsWith('/release')) return {};
});
