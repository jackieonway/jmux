// Real interactive Claude, isolated HOME and a local Messages API fixture.
const fs = require('node:fs');
const http = require('node:http');
const { execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');
module.exports = async ({ home, env, listen }) => {
  const cli = execFileSync('which', ['claude'], { env: process.env }).toString().trim();
  let requests = 0, receivedImage = false, receivedFile = false, requestedPermission = false;
  const port = await listen(http.createServer(async (req, res) => {
    let data = ''; for await (const chunk of req) data += chunk;
    if (!req.url.startsWith('/v1/messages')) return res.writeHead(404).end();
    requests++;
    const body = JSON.parse(data);
    if (data.includes('"type":"image"') && data.includes('fixture-image')) receivedImage = true;
    if (data.includes('fixture-file') && data.includes('notes.txt: ')) receivedFile = true;
    if (data.includes('fixture-permission')) console.log('权限测试请求:', body.model, JSON.stringify(body.messages?.at(-1)).slice(0,500));
    if (!requestedPermission && body.messages?.at(-1)?.content?.some(c => c.text === 'fixture-permission')) {
      requestedPermission = true;
      res.writeHead(200, {'Content-Type':'text/event-stream'});
      const event = (type, values) => res.write(`event: ${type}\ndata: ${JSON.stringify({type, ...values})}\n\n`);
      event('message_start', {message:{id:'msg-permission',type:'message',role:'assistant',model:body.model,content:[],usage:{input_tokens:10,output_tokens:1},stop_reason:null}});
      event('content_block_start', {index:0,content_block:{type:'tool_use',id:'toolu_fixture',name:'Bash',input:{}}});
      event('content_block_delta', {index:0,delta:{type:'input_json_delta',partial_json:JSON.stringify({command:`touch ${home}/permission-sentinel`,description:'isolated test'})}});
      event('content_block_stop',{index:0}); event('message_delta',{delta:{stop_reason:'tool_use',stop_sequence:null},usage:{output_tokens:1}}); event('message_stop',{}); res.end(); return;
    }
    require('../../tests/claude-response.cjs')(res, body);
  }));
  fs.writeFileSync(home + '/claude', `#!/bin/sh
export CLAUDE_CONFIG_DIR="$HOME/.claude" ANTHROPIC_API_KEY=local-fixture-only ANTHROPIC_BASE_URL=http://127.0.0.1:${port} CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 DISABLE_AUTOUPDATER=1
exec '${cli}' --bare --strict-mcp-config --tools 'Bash,AskUserQuestion' --model claude-sonnet-4-5 "$@"
`, {mode:0o700});
  env.CLAUDE_CONFIG_DIR = home + '/.claude';
  fs.mkdirSync(home + '/.claude/skills/demo-skill', {recursive:true});
  fs.writeFileSync(home + '/.claude/skills/demo-skill/SKILL.md', '---\nname: demo-skill\ndescription: 示例技能\n---\n说明');
  fs.writeFileSync(home + '/workspace-note.txt', 'workspace-content');
  return async page => {
    const button = name => page.getByRole('button', {name, exact:true});
    page.on('console', msg => console.log('浏览器:', msg.type(), msg.text()));
    await page.goto(new URL('/#/new', page.url()).href);
    await page.getByRole('button', {name:/Claude/}).click();
    await page.getByLabel('名称').fill('chatfixture');
    await page.getByLabel('权限').selectOption('default');
    await button('创建专用会话').click(); await button('确认创建').click();
    console.log('已提交创建');
    try { await page.getByText('已连接 Claude').waitFor({timeout:20000}); } catch (e) { console.log('当前页面:', await page.locator('body').innerText()); throw e; }
    console.log('对话已连接');
    await page.getByLabel('消息').fill('@wknt');
    await page.getByRole('option',{name:/workspace-note.txt/}).click();
    assert.equal(await page.getByLabel('消息').inputValue(),`@${home}/workspace-note.txt `);
    console.log('Claude 对话模糊引用通过');
    if (process.env.JMUX_ARCHIVE_TEST) {
      await button('返回').click();
      await button('更多操作').click();
      await button('归档').click();
      await page.getByText('已归档 (1)').waitFor();
      await page.reload();
      await button('已归档 (1)').click();
      await button('更多操作').click();
      await button('取消归档').click();
      await page.locator('.swipe').waitFor({state:'detached'});
      await button('返回未归档').click();
      await page.getByText('chatfixture',{exact:true}).click();
      await page.getByText('已连接 Claude').waitFor();
      console.log('Claude 归档、刷新保持、恢复和原终端重连通过');
      return;
    }
    await page.getByLabel('消息').fill('not-an-approval'); await page.waitForTimeout(1000);
    assert(await button('发送').isDisabled(), '初始化确认期间不得发送普通消息');
    await page.getByLabel('消息').fill('');
    await button('查看并处理 Claude 提示').click();
    await page.waitForTimeout(3000); console.log('对话内提示:', await page.locator('.chat-terminal-screen').innerText());
    await page.waitForFunction(text => document.querySelector('.chat-terminal-screen')?.textContent.includes(text), 'Choose the text style', {timeout:20000});
    await button('确认').click();
    await page.waitForFunction(text => document.querySelector('.chat-terminal-screen')?.textContent.includes(text), 'Detected a custom API key', {timeout:20000});
    await button('↑').click(); await button('确认').click();
    await page.waitForFunction(text => document.querySelector('.chat-terminal-screen')?.textContent.includes(text), 'Security notes', {timeout:20000});
    await button('确认').click();
    await page.waitForFunction(dir => {
      const text = document.querySelector('.chat-terminal-screen')?.textContent || '';
      return text.includes(dir) && /Accessing workspace|Trust this folder\?/.test(text);
    }, home, {timeout:20000});
    await button('↓').click(); await button('确认').click();
    await page.getByLabel('消息').fill('fixture-first');
    try { await button('发送').click({timeout:30000}); } catch(e) { console.log('无法发送，状态:',await page.locator('body').innerText(),'终端:', await page.locator('.chat-terminal-screen').innerText()); throw e; } console.log('已发送消息');
    try { await page.getByText('fixture-first', {exact:true}).first().waitFor({timeout:30000}); } catch(e) { console.log('发送后页面:', await page.locator('body').innerText(), '模型请求数:', requests); throw e; }
    try { await page.getByText('local-reply', {exact:true}).first().waitFor({timeout:30000}); } catch (e) {
      console.log('未见回复，页面:', await page.locator('body').innerText(), '模型请求:', requests);
      await button('终端').click(); await button('连接').click(); await page.waitForTimeout(1500);
      console.log('终端:', await page.locator('.terminal-pane').innerText()); throw e;
    }
    assert(requests > 0);
    const sessionId=await page.locator('[data-route=dedicated]').getAttribute('data-target');
    const transcript=`${home}/.claude/projects/${home.replace(/[^a-z0-9]/gi,'-')}/${sessionId}.jsonl`;
    const observed=fs.readFileSync(transcript,'utf8').trim().split('\n').map(line=>JSON.parse(line)).filter(row=>row.type==='assistant');
    assert(observed.some(row=>row.message?.stop_reason==='end_turn'),'Claude 完成通知需要转录中的 end_turn 标记');
    console.log('真实 Claude 转录包含完成通知标记');
    if (process.env.JMUX_REVIEW) await page.screenshot({path: process.env.JMUX_REVIEW + '/claude-chat.png'});
    await page.locator('input[type=file]').setInputFiles({name:'notes.txt', mimeType:'text/plain', buffer:Buffer.from('hello fixture')});
    await page.getByLabel('消息').fill('fixture-file');
    await button('发送').click({timeout:30000});
    await page.getByText('fixture-file', {exact:false}).first().waitFor({timeout:30000});
    try { await page.waitForFunction(() => document.querySelector('textarea[aria-label="消息"]')?.value === '', null, {timeout:30000}); } catch(e) { console.log('草稿未确认:', await page.locator('body').innerText(), await page.evaluate(async () => (await fetch('/api/providers/dedicated/' + location.hash.split('/').at(-1) + '/history')).json())); throw e; }
    const png = await page.evaluate(() => document.createElement('canvas').toDataURL().split(',')[1]);
    await page.locator('input[type=file]').setInputFiles({name:'picture.png', mimeType:'image/png', buffer:Buffer.from(png,'base64')});
    await page.getByLabel('消息').fill('fixture-image');
    await button('发送').click({timeout:30000});
    await page.getByText('fixture-image', {exact:false}).first().waitFor({timeout:30000});
    try { await page.waitForFunction(() => document.querySelector('textarea[aria-label="消息"]')?.value === '', null, {timeout:30000}); } catch(e) { console.log('图片未确认:', await page.locator('body').innerText(), await page.evaluate(async () => (await fetch('/api/providers/dedicated/' + location.hash.split('/').at(-1) + '/history')).json())); throw e; }
    assert(requests >= 3);
    assert(receivedImage, '模型请求应收到图片'); assert(receivedFile, '模型请求应收到普通文件路径');
    await page.getByRole('button', {name:'放大图片'}).first().waitFor({timeout:10000});
    assert.equal(await page.getByText(/Image: source:/).count(), 0);
    await button('工具').click();
    await button('workspace-note.txt').click();
    await page.getByText('workspace-content').waitFor();
    await button('返回目录').click();
    await button('↑ ' + home).click();
    await button('↑ /tmp').waitFor();
    await button('技能').click(); await page.getByText('示例技能').first().waitFor();
    await page.getByRole('button').filter({hasText:'demo-skill'}).filter({hasText:'user'}).click();
    assert((await page.getByLabel('消息').inputValue()).startsWith('/demo-skill'));
    await page.getByLabel('消息').fill('原有草稿');
    await button('工具').click(); await button('模型').click();
    await page.getByRole('button').filter({hasText:/haiku/i}).first().click({timeout:20000});
    await page.getByText('Claude 需要你的选择').waitFor({timeout:30000});
    await page.waitForFunction(() => document.querySelector('.chat-terminal-screen .xterm-rows')?.textContent.includes('Switch model?'), null, {timeout:30000});
    await page.locator('.prompt-choices button').first().click();
    try { await page.waitForFunction(() => !document.querySelector('textarea[aria-label="消息"]')?.readOnly, null, {timeout:30000}); } catch(e) { console.log('确认模型后:', await page.locator('body').innerText(), await page.evaluate(async () => (await fetch('/api/providers/dedicated/' + location.hash.split('/').at(-1) + '/history')).json())); throw e; }
    assert.equal(await page.getByLabel('消息').inputValue(), '原有草稿');
    await page.getByLabel('消息').fill('fixture-permission');
    await button('发送').click({timeout:30000});
    await page.waitForFunction(() => document.querySelector('textarea[aria-label="消息"]')?.value === '', null, {timeout:30000});
    await page.getByText('Claude 需要你的选择').waitFor({timeout:30000});
    await page.waitForFunction(() => document.querySelector('.chat-terminal-screen')?.textContent.includes('permission-sentinel'), null, {timeout:30000});
    console.log('权限提示:', await page.locator('.chat-terminal-screen').innerText());
    assert(await button('发送').isDisabled(), '权限选择期间不得发送普通消息');
    const promptText = await page.locator('.chat-terminal-screen').innerText();
    const deny = promptText.match(/(?:^|\n)\s*(?:[❯›]\s*)?(\d+)\. No(?:\s|$)/);
    assert(deny, '权限提示应包含拒绝选项');
    await page.getByRole('button', {name: new RegExp(`^${deny[1]}\\. No`)}).click();
    await page.waitForFunction(() => !document.querySelector('.prompt-keys'), null, {timeout:30000});
    assert(!fs.existsSync(home + '/permission-sentinel'), '拒绝后不得执行命令');
    await button('终端').click(); await button('连接').click();
    await button('Tab').waitFor({timeout:10000});
    await button('对话').click();
    await page.getByText('fixture-first', {exact:true}).first().waitFor();
    console.log('真实 Claude 交互 TUI：独立会话绑定、对话收发与终端切换通过');
  };
};
