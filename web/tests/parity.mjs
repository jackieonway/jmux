import { chromium } from "playwright";
import fs from "node:fs";
import path from "node:path";
import assert from "node:assert/strict";
import { bundle } from "./server.mjs";
process.umask(0o077);
const root = process.env.JMUX_REVIEW,
  g1 = process.env.JMUX_G1;
assert(path.isAbsolute(root) && path.isAbsolute(g1));
const png = (file) =>
  "data:image/png;base64," + fs.readFileSync(file, "base64");
const browser = await chromium.launch({
  executablePath: chromium.executablePath(),
});
try {
  const page = await browser.newPage({
    viewport: { width: 1200, height: 1100 },
  });
  const scores = {};
  for (const file of fs
    .readdirSync("tests/golden")
    .filter((f) => f.endsWith(".png"))) {
    const images = [
      png("tests/golden/" + file),
      png(path.join(root, "g1/candidate", file)),
    ];
    scores[file] = await page.evaluate(async (urls) => {
      const c = document.createElement("canvas");
      c.width = 390;
      c.height = 844;
      const ctx = c.getContext("2d");
      const [a, b] = await Promise.all(
        urls.map(async (src) => {
          const i = new Image();
          i.src = src;
          await i.decode();
          if (i.width !== 390 || i.height !== 844) throw Error("尺寸");
          ctx.drawImage(i, 0, 0);
          return ctx.getImageData(0, 0, 390, 844).data;
        }),
      );
      let count = 0;
      for (let i = 0; i < a.length; i += 4)
        if (a[i] !== b[i] || a[i + 1] !== b[i + 1] || a[i + 2] !== b[i + 2])
          count++;
      return count;
    }, images);
  }
  assert.equal(Object.keys(scores).length, 16);
  console.log(scores);
  fs.writeFileSync(
    path.join(root, "golden.json"),
    JSON.stringify(scores, null, 2),
  );
  const titles = [
    "首次配对",
    "导航与返回",
    "终端列表",
    "项目列表",
    "共享会话",
    "Codex 对话",
    "代码消息",
    "多行草稿",
    "工作区文件",
    "命令审批",
    "终端镜像",
    "新建",
    "状态",
    "设置",
  ];
  const differences = [
    "沿用 G1：独立品牌，配对码始终掩码。",
    "同一终端列表下方的四入口。保持返回与选中状态，图标采用自绘线稿。",
    "沿用 G1：优先标出镜像和专用边界，刷新有独立入口。",
    "沿用 G1：不猜项目展示名，缺活动时间以来源代替。",
    "共享 Claude 是只读镜像，去掉输入器、结束和写入控件；未提供消息时间时留空。",
    "页头、首气泡和输入区位置未变。增加复制消息、工具、文件、展开及连接状态，详见下方四组冻结图对照。",
    "长代码块内滚动，可分开复制代码和整条消息；共享页没有输入区。",
    "多行草稿与文本发送；本场景未授予上传，隐藏附件选择；保留展开和连接状态。",
    "工作区面板用文字关闭，路径与父目录合并，列出授权范围内可插入的文件。",
    "参考为内联审批，候选将操作放在点开后显示的底部面板，并显式列出目标线程及允许项。",
    "参考为交互附着被拒后转镜像，候选直接进入只读镜像，不显示键盘写入控件。",
    "默认 Codex、受限权限。名称和模型独立填写；不提供全权限开关。",
    "使用采样时刻、分钟窗口与绝对重置时间；未知不补零。采集授权仅在设置页确认。",
    "通知仅保留现有偏好与未启用提示；按设备提供授权、退出和浏览器安装说明。",
  ];
  const rows = titles.map((title, i) => {
    const id = "U" + String(i + 1).padStart(2, "0"),
      key = id + "-light-normal.png",
      frozen = [1, 3, 4, 6].includes(i + 1);
    const ref = png(
        path.join(frozen ? g1 : root, frozen ? "measure" : "reference", key),
      ),
      candidate = png(
        path.join(
          root,
          frozen ? "g1/candidate" : "candidate",
          frozen ? key : id + ".png",
        ),
      );
    return `<article id="${id}"><h2>${id} ${title}</h2><p>${differences[i]}</p><img src="${ref}"><img src="${candidate}"></article>`;
  });
  const css =
    "body{margin:0 auto;font:15px system-ui;background:#e7eef3;color:#18333c}article{margin:auto;width:800px;break-inside:avoid}h2{margin:6px;font-size:16px}img{width:49%;margin-right:1%}";
  for (const i of [0, 6, 12]) {
    await page.setContent(
      `<style>${css}body{display:grid;grid-template-columns:repeat(3,1fr)}article{width:396px}</style>` +
        rows.slice(i, i + 6).join(""),
    );
    await page.evaluate(() =>
      Promise.all([...document.images].map((i) => i.decode())),
    );
    await page.screenshot({
      path: path.join(root, `sheet-${i}.png`),
      fullPage: true,
    });
  }
  const changed = Object.entries(scores)
    .filter(([, n]) => n > 390 * 844 * 0.005)
    .map(([name, n]) => {
      const a = fs.readFileSync(
        path.join(g1, "candidate", name.replace(".png", ".json")),
        "utf8",
      );
      const b = fs.readFileSync(
        path.join(root, "g1/candidate", name.replace(".png", ".json")),
        "utf8",
      );
      const stable =
        JSON.stringify(JSON.parse(a)) === JSON.stringify(JSON.parse(b));
      return `<article><h2>${name} · ${((n / 329160) * 100).toFixed(3)}%</h2><p>${stable ? "已测定位框无变化" : "定位框需核对"}。左：已签收 G1 · 右：本次候选。</p><img src="${png("tests/golden/" + name)}"><img src="${png(path.join(root, "g1/candidate", name))}"></article>`;
    })
    .join("");
  fs.writeFileSync(
    path.join(root, "index.html"),
    `<!doctype html><meta charset="utf-8"><style>${css}header{max-width:800px;margin:auto}</style><header><h1>JMux · 阶段 17 · 待复核</h1><a href="#regression">跳到超过 0.5% 的自回归图</a><p>2026-12-20 · 左：隔离参考 9b0905f，右：候选 ${bundle.version} / ${bundle.revision}。${browser.version()}，390×844，浅色，中文，UTC，合成响应。非设备验收。U01、U03、U04 沿用 G1 已批准范围，其余差异待复核。本报告不授权默认切换。</p><p>冻结金图逐像素自回归（非原版相似度），每图 329160 像素，差异数：</p><pre>${JSON.stringify(scores, null, 2)}</pre></header>` +
      rows.join("") +
      `<article id="regression"><h2>自回归人工复核</h2>390×844 全图 RGB，未加遮罩；左图为冻结金图，不是原版。</article>` +
      changed,
  );
} finally {
  await browser.close();
}
