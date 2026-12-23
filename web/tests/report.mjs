// 只在私有取证目录生成离线报告；不在 dist 中提供评审入口。
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { bundle } from "./server.mjs";
import { createHash } from "node:crypto";
process.umask(0o077);
const root = process.env.JMUX_REVIEW;
assert(root && path.isAbsolute(root));
const file = (...parts) => path.join(root, ...parts),
  read = (...parts) => fs.readFileSync(file(...parts)),
  json = (...parts) => JSON.parse(read(...parts));
const records = [];
const pages = {
  U01: [
    "配对与登录",
    "首次配对",
    "通行密钥不可用",
    "设备绑定及主机信息；登录、切换、模拟取消和兼容性引导。",
    "JMux 使用独立标题、图形及设备名；配对码始终掩码。无 WebAuthn 时先禁用提交并给出系统浏览器引导，原版点击后显示通用错误。",
  ],
  U03: [
    "终端列表",
    "多状态终端",
    "发现失败保留旧列表",
    "搜索、筛选、触摸左滑、关闭、刷新失败与重试。",
    "卡片按真实身份标明只读镜像或专用终端。左滑查看，不提供共享写入。时间字段为采样时间，不替代活动时间；独立刷新按钮与文字状态保留。",
  ],
  U04: [
    "Codex 项目",
    "活动项与保存目录",
    "目录失败，有活动项",
    "合并分组、分页、失败重试、进入对话。",
    "只使用已证实的项目标识，不猜项目展示名；无更新时间改示来源。异常时显示部分可用，重试只请求失败源。",
  ],
  U06: [
    "共享对话",
    "已订阅并可输入",
    "外端换轮，旧稿待复核",
    "从列表进入、外端换轮、旧稿确认和返回保位。下方另有真实双端记录。",
    "原版轮询，候选版按视图订阅。缺消息时间不补值；文本纵切暂不包含复制、附件、技能等后续功能。新轮或换视图后显式复核，受理不等于完成。",
  ],
};
const labels = {
  header: "页头",
  card: "首卡",
  nav: "底栏",
  icon: "图标框",
  bubble: "消息起点",
  composer: "输入区",
  next: "第二卡",
};
const encode = (file, type) => `data:${type};base64,${file.toString("base64")}`;
const digest = (b) => createHash("sha256").update(b).digest("hex");
const browser = await chromium.launch({
  executablePath: chromium.executablePath(),
});
try {
  const page = await browser.newPage({ viewport: { width: 780, height: 844 } });
  const html = [];
  let n = 0;
  for (const [id, [title, normal, error, demo, reason]] of Object.entries(
    pages,
  )) {
    const movie = read("candidate", id + ".webm");
    assert(movie.length > 2000);
    html.push(
      `<section id="${id}"><h2>${id}　${title}</h2><p>${reason}</p><details><summary>播放候选端合成演示　·　${demo}</summary><video preload="metadata" controls playsinline src="${encode(movie, "video/webm")}"></video></details>`,
    );
    for (const theme of ["light", "dark"])
      for (const state of ["normal", "error"]) {
        const key = [id, theme, state].join("-"),
          rid = "R" + String(++n).padStart(2, "0");
        const left = read("measure", key + ".png"),
          right = read("candidate", key + ".png");
        assert(!left.equals(right));
        const a = json("measure", key + ".json"),
          b = json("candidate", key + ".json");
        const fields = {
          U01: ["header", "card"],
          U03: ["header", "card", "nav", "icon", "next"],
          U04: [
            "header",
            "card",
            "nav",
            "icon",
            ...(state === "normal" ? ["next"] : []),
          ],
          U06: ["header", "bubble", "composer"],
        }[id];
        const rows = [],
          marks = [];
        for (const field of fields) {
          assert(a[field] && b[field], `${key} ${field}`);
          const diff = a[field].map((x, i) => +(b[field][i] - x).toFixed(3));
          assert(
            diff.every((x) => Math.abs(x) <= (field === "icon" ? 2 : 4)),
            `${key} ${field} 越界`,
          );
          rows.push(
            `<tr><td>${labels[field]}</td><td>${a[field].join(" / ")}</td><td>${b[field].join(" / ")}</td><td>${diff.join(" / ")}</td></tr>`,
          );
          for (const [side, box] of [a[field], b[field]].entries())
            marks.push(
              `<i title="${labels[field]}" style="left:${((side * 390 + box[0]) * 100) / 780}%;top:${(box[1] * 100) / 844}%;width:${(box[2] * 100) / 780}%;height:${(box[3] * 100) / 844}%"></i>`,
            );
        }
        if (a.next) {
          const gap = (v) => v.next[1] - v.card[1] - v.card[3];
          assert(Math.abs(gap(a) - gap(b)) <= 2);
          rows.push(
            `<tr><td>卡片间距</td><td>${gap(a)}</td><td>${gap(b)}</td><td>${gap(b) - gap(a)}</td></tr>`,
          );
        }
        await page.setContent(
          `<style>body{margin:0;display:flex}</style><img src="${encode(left, "image/png")}"><img src="${encode(right, "image/png")}">`,
        );
        assert(
          await page.evaluate(() =>
            [...document.images].every(
              (i) => i.naturalWidth === 390 && i.naturalHeight === 844,
            ),
          ),
        );
        const pair = await page.screenshot({ path: file(rid + ".png") });
        const heading = `${rid}　${theme === "dark" ? "深色" : "浅色"} · ${state === "normal" ? normal : error}`;
        records.push({
          rid,
          key,
          reference: digest(left),
          candidate: digest(right),
          pair: digest(pair),
          geometry: { reference: a, candidate: b },
        });
        html.push(
          `<article data-theme="${theme}" data-case="${state}" id="${rid}"><h3>${heading}</h3><div class="names"><b>原版 · 9b0905f</b><b>JMux · ${bundle.revision.slice(0, 12)}</b></div><div class="pair"><img alt="${heading}" src="${encode(pair, "image/png")}">${marks.join("")}</div><details><summary>展开定位数据　·　横坐标 / 纵坐标 / 宽 / 高（CSS px）</summary><div class="scroll"><table><thead><tr><th>测点</th><th>原版</th><th>候选</th><th>候选 − 原版</th></tr></thead><tbody>${rows.join("")}</tbody></table></div></details></article>`,
        );
      }
    html.push("</section>");
  }
  const trace = json("dual.json");
  assert.equal(trace.length, 11);
  const escape = (x) =>
    String(x).replaceAll("&", "&amp;").replaceAll("<", "&lt;");
  const report = `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'none';style-src 'unsafe-inline';img-src data:;media-src data:;script-src 'unsafe-inline'"><title>JMux · G1 四屏评审</title><style>
 *{box-sizing:border-box}body{background:#0c1523;color:#effaff;margin:auto;width:min(100%,820px);padding:0 20px 80px;font:15px/1.65 system-ui,sans-serif}h1{font-size:clamp(26px,5vw,42px);letter-spacing:-1px;margin:32px 0 4px}p{color:#bdcbd9}small,summary,a,h2{color:#70e4d5}nav{position:sticky;top:0;background:#0c1523f7;z-index:3;display:flex;flex-wrap:wrap;align-items:center;gap:12px;padding:14px 0;border-bottom:1px solid #264151}a{font-weight:bold;text-decoration:none}select{padding:6px;border-radius:5px;background:#1b3048;color:white;border:0}section,article{scroll-margin-top:112px}section{padding-top:24px}article{margin:28px 0 60px}.names{display:flex;justify-content:space-around;background:#203245;padding:8px 0;font-size:13px}.pair{position:relative}.pair:after{content:'';position:absolute;left:50%;top:0;bottom:0;border-left:1px solid #8298a5}img{width:100%;display:block}i{display:none;position:absolute;outline:1px dashed #ff574d}body.show i{display:block}summary{cursor:pointer;padding:12px 0}video{width:min(100%,390px);display:block;margin:auto}table{width:100%;text-align:left;font-size:13px;white-space:nowrap}td{padding:7px;border-bottom:1px solid #284154}.scroll{overflow:auto}code{overflow-wrap:anywhere;color:#a6c9f4}h3{font-size:16px}li{padding:6px}strong{color:#ffcf87}</style></head><body>
 <h1>JMux　四屏对照</h1><small>G1　/　16 组　·　390 × 844　·　中文　·　待逐屏确认</small>
 <p>左侧为隔离导出的原版，右侧为候选版。两端采用固定合成响应、Chromium ${browser.version()}、DPR 1、系统默认字号及 Noto Sans SC，时钟固定在 2026-12-19 08:00 UTC。原版合成 HTTP 回环，候选合成 HTTPS；字体、品牌、安全文案和权限差异需人工检查。无像素相似度评分、无遮罩。</p>
 <p>JMux ${bundle.version}　<code>${bundle.revision}</code><br>原版 2.6.4　<code>9b0905f · index-DbjbKS7O.js · index-BkCka_3Z.css</code></p>
 <nav>${Object.keys(pages)
   .map((k) => `<a href="#${k}">${k}</a>`)
   .join(
     "",
   )}<a href="#dual">双端</a><select aria-label="主题" id="theme"><option value="">双主题</option><option value="light">浅色</option><option value="dark">深色</option></select><select aria-label="场景" id="mode"><option value="">全部场景</option><option value="normal">正常</option><option value="error">异常</option></select><label><input type="checkbox" id="mark">测量框</label></nav>
 ${html.join("")}
 <section id="dual"><h2>真实双端操作记录 · U06</h2><p>隔离 Rust 服务、Chromium 虚拟认证器、Codex CLI 0.172.0 App Server 和独立客户端。<strong>本地模型桩，不是真机或在线模型。</strong> 顺序和耗时来自本次测试，未记录正文与标识。上方视频为候选界面合成演示。</p><ol>${trace.map((x) => `<li>+${Number(x.ms)} ms　<b>${escape(x.actor)}</b>　${escape(x.action)}</li>`).join("")}</ol><p>请逐屏说明通过或需调整的差异。通过仅冻结本轮基准，不代表真机、默认切换或部署授权。</p></section>
 <script>const theme=document.querySelector('#theme'),mode=document.querySelector('#mode');theme.onchange=mode.onchange=()=>document.querySelectorAll('article').forEach(el=>{el.hidden=!!(theme.value&&theme.value!==el.dataset.theme||mode.value&&mode.value!==el.dataset.case)});document.querySelector('#mark').onchange=e=>document.body.classList.toggle('show',e.target.checked)</script></body></html>`;
  fs.writeFileSync(file("index.html"), report);
  fs.writeFileSync(
    file("measurements.json"),
    JSON.stringify({ revision: bundle.revision, records }, null, 2),
  );
  await page.goto(new URL("file://" + file("index.html")).href);
  await page.waitForFunction(
    () =>
      [...document.querySelectorAll("video")].every(
        (v) => v.readyState >= 1 && v.duration > 1,
      ),
    null,
    { timeout: 10000 },
  );
  assert.equal(await page.locator("article").count(), 16);
  await page.selectOption("#mode", "error");
  await page.selectOption("#theme", "dark");
  assert.equal(await page.locator("article:visible").count(), 4);
  await page.check("#mark");
  assert((await page.locator("i:visible").count()) > 10);
  assert(
    await page.evaluate(() =>
      [...document.images].every(
        (i) => i.naturalWidth === 780 && i.naturalHeight === 844,
      ),
    ),
  );
  console.log("16 对图、测点、四段视频、双端记录和报告筛选通过");
} finally {
  await browser.close();
}
