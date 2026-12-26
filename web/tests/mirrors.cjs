// 仅管理测试 HOME 下显式创建的私有 tmux socket 与合成终端。
const assert = require("node:assert/strict");
const fs = require("node:fs");
const {execFileSync} = require("node:child_process");
module.exports = ({home,opts,until})=>{
  const socket = home+"/mirror.sock";
  opts.env.JMUX_TMUX_SOCKETS = JSON.stringify([{path:socket}]);
  fs.symlinkSync("/usr/bin/tmux",home+"/tmux");
  fs.writeFileSync(home+"/codex",`#!${process.execPath}
const fs=require("node:fs");
process.stdin.setRawMode(true);
process.stdin.on("data",()=>fs.writeFileSync("input","unexpected"));
process.stdout.write("MIRROR-READY");
`,{mode:0o700});
  const tmux=(...args)=>execFileSync("/usr/bin/tmux",["-f","/dev/null","-S",socket,...args],opts).toString();
  return async page=>{
    tmux("new-session","-d","-s","mirror",home+"/codex","fixture");
    try {
      const screen=()=>tmux("capture-pane","-p","-t","mirror");
      const identity=()=>tmux("display-message","-p","-t","mirror","#{pane_id} #{pane_pid} #{pane_width} #{pane_height} #{session_name} #{@jmux_alias}");
      await until(()=>screen().includes("MIRROR-READY"));
      const before=[screen(),identity()];
      const results=await page.evaluate(async()=>{
        const {sessions}=await (await fetch("/api/jmux/sessions")).json();
        const row=sessions.find(s=>s.provider==="codex");
        if(!row?.tmux || !row.generation)throw Error("无法识别独立镜像夹具");
        const attempt=frame=>new Promise((resolve,reject)=>{
          const ws=new WebSocket("/shell");
          const timer=setTimeout(()=>{ws.close();reject(Error("镜像超时"))},5000);
          ws.onopen=()=>ws.send(JSON.stringify({type:"init",mode:"typed-attach",shellProtocolVersion:1,
            tmux:row.tmux,generation:row.generation}));
          ws.onmessage=e=>{
            const msg=JSON.parse(e.data);
            if(msg.type==="output" && msg.data.includes("MIRROR-READY"))ws.send(JSON.stringify(frame));
            if(msg.type==="error"){clearTimeout(timer);resolve(msg.code);ws.close()}
          };
        });
        const answers=[];
        for(const frame of [{type:"input",data:"x"},{type:"resize",cols:201,rows:99},
          {type:"rename",title:"bad"},{type:"close"},{type:"approval",approved:true}])answers.push(await attempt(frame));
        return answers;
      });
      assert.deepEqual(results,Array(5).fill("SHARED_READ_ONLY"));
      assert.deepEqual([screen(),identity()],before);
      assert(!fs.existsSync(home+"/input"));
      console.log("真实 tmux 发现与 WSS 镜像通过，五类操作被拒绝，源屏幕、进程及尺寸不变");
    } finally { tmux("kill-server"); }
  };
};
