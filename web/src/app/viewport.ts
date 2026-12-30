import { inInstalledWindow } from "./displayMode";

const viewport = window.visualViewport;
const keyboard = (
  navigator as Navigator & {
    virtualKeyboard?: EventTarget & { readonly boundingRect: DOMRect; show?: () => void; hide?: () => void };
  }
).virtualKeyboard;
const root = document.documentElement;
const editorSelector = ".composer textarea";
const ios = /iPhone|iPad|iPod/.test(navigator.platform) ||
  (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);

// 只对真实触摸打开的竖屏输入框启用补偿，不能凭焦点推断键盘常开。
type TouchSession = {
  editor: HTMLTextAreaElement;
  width: number;
  resting: number;
  settled: boolean;
  measured: boolean;
  adjusted: number;
};
let touch: TouchSession | undefined;
let lastLayout = "";
let hadKeyboardRect = false;
let installedProbe: number | undefined;
let observed = "";
const installedWindow = () => inInstalledWindow();
root.toggleAttribute("data-installed-window", installedWindow());
export function keyboardLayout() {
  return lastLayout;
}

function safeHeight(requested: number, resting: number) {
  // 给标题、校准条、滚动底栏保留空间，避免向下调到连校准条也被盖住。
  return Math.min(Math.round(resting * 0.74), Math.max(320, requested));
}

function initialHeight(width: number, resting: number) {
  let inset = 0;
  try {
    inset = Number(localStorage.getItem(`jmux.ui.keyboard-inset.${width}`));
  } catch {}
  // 没有任何可用高度信号时先让出下半屏附近的空间，允许按实际键盘微调。
  return safeHeight(
    inset > 0 ? resting - inset : Math.round(resting * 0.57),
    resting,
  );
}

export function adjustKeyboard(delta: number) {
  if (!touch || !root.hasAttribute("data-keyboard-assist")) return;
  touch.adjusted = safeHeight(touch.adjusted + delta, touch.resting);
  try {
    localStorage.setItem(
      `jmux.ui.keyboard-inset.${touch.width}`,
      String(touch.resting - touch.adjusted),
    );
  } catch {}
  settleComposer();
}

export function enableKeyboardAssist() {
  const editor = document.activeElement;
  if (!(editor instanceof HTMLTextAreaElement) || !editor.matches(editorSelector)) return;
  if (root.hasAttribute("data-keyboard")) return;
  touch = { editor, width:innerWidth, resting:innerHeight, adjusted:initialHeight(innerWidth, innerHeight), measured:false, settled:true };
  settleComposer();
}

export function closeKeyboard() {
  const editor = document.activeElement;
  touch = undefined;
  if (editor instanceof HTMLTextAreaElement && editor.matches(editorSelector)) editor.blur();
  try { keyboard?.hide?.(); } catch { /* Native blur remains the fallback. */ }
  settleComposer();
  scheduleComposer();
}

function settleComposer() {
  const editor = document.activeElement;
  const visual = viewport?.height || innerHeight;
  const height = Math.min(innerHeight, visual);
  const top = Math.max(
    0,
    Math.min(viewport?.offsetTop ?? 0, innerHeight - height),
  );
  const rect = keyboard?.boundingRect;
  // 两个来源可能同时报告键盘，不能重复扣减。
  const edge =
    rect && rect.height > 0 && rect.top > top
      ? Math.min(height, rect.top - top)
      : height;
  let visible = edge;
  if (
    touch &&
    (touch.width !== innerWidth ||
      !touch.editor.isConnected ||
      document.hidden ||
      Math.abs((viewport?.scale ?? 1) - 1) > 0.01)
  )
    touch = undefined;
  const shrinking = touch && touch.resting - edge >= 80;
  if (touch?.measured && !shrinking && !rect?.height && height >= innerHeight - 1) {
    // A return to the resting viewport ends the old assist session, even if IME close kept focus.
    touch = undefined;
  }
  if (touch && touch.editor === editor) {
    if (shrinking || innerHeight - edge >= 80) {
      // 一旦原生尺寸生效，就消耗本次触摸。返回键收起键盘即使没失焦也不再补偿。
      touch.measured = true;
    } else if (touch.settled && !touch.measured) {
      visible = Math.min(edge, touch.adjusted);
    }
  }
  const assist = visible < edge;
  const installed = installedWindow();
  const editing = !!editor?.matches(editorSelector);
  const keyboardOpen = assist || !!shrinking || !!rect?.height || height < innerHeight - 1;
  root.toggleAttribute("data-installed-window", installed);
  monitorInstalledViewport(installed && !document.hidden && editing);
  root.toggleAttribute("data-editor-focus", editing);
  root.toggleAttribute("data-keyboard-assist", assist);
  root.toggleAttribute("data-keyboard", keyboardOpen);
  root.style.setProperty("--visible-height", `${visible}px`);
  root.style.setProperty("--visible-top", `${top}px`);
  const anchorToPage = ios && editing && keyboardOpen;
  root.toggleAttribute("data-ios-keyboard", anchorToPage);
  if (anchorToPage) {
    // WebKit can scroll the document to reveal the native caret while offsetTop stays zero.
    root.style.setProperty("--composer-page-top", `${Math.max(0, scrollY) + top}px`);
  } else {
    root.style.removeProperty("--composer-page-top");
  }
  if (!editing || !editor) return;
  const footer = editor.closest("footer");
  if (!footer) return;
  // 建议列表、附件等可能将输入框挤出可滚动的底栏。
  const composer = editor.closest(".composer")!;
  const box = (
    composer.clientHeight <= footer.clientHeight ? composer : editor
  ).getBoundingClientRect();
  const bounds = footer.getBoundingClientRect();
  if (box.bottom > bounds.bottom)
    footer.scrollTop += box.bottom - bounds.bottom;
  else if (box.top < bounds.top) footer.scrollTop -= bounds.top - box.top;
  // 仅保留本页最后一次测量值供设置页核对，不记录输入内容或上报。
  if (touch?.measured && !shrinking && innerHeight - edge < 80) return;
  lastLayout = [
    innerHeight,
    visual,
    top,
    rect?.height ?? 0,
    bounds.bottom,
    editor.getBoundingClientRect().bottom,
  ]
    .map(Math.round)
    .join(" / ");
}

let frame = 0;
function monitorInstalledViewport(active: boolean) {
  if (!active) {
    if (installedProbe !== undefined) clearInterval(installedProbe);
    installedProbe = undefined;
    return;
  }
  if (installedProbe !== undefined) return;
  const signature = () => [innerWidth,innerHeight,viewport?.height,viewport?.offsetTop,viewport?.scale,keyboard?.boundingRect?.top,keyboard?.boundingRect?.height,ios ? scrollY : 0].join("/");
  observed = signature();
  // Some standalone windows update the measurements without delivering resize/scroll events.
  installedProbe = window.setInterval(() => {
    const next = signature();
    if (next !== observed) { observed = next; scheduleComposer(); }
  }, 120);
}
function scheduleComposer() {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    settleComposer();
  });
}
let settleTimers: number[] = [];
function composerFocus(event: Event) {
  const editor = event.target;
  if (
    !(editor instanceof HTMLTextAreaElement) ||
    !editor.matches(editorSelector)
  )
    return;
  if (event.type === "focusout" && touch?.editor === editor) touch = undefined;
  scheduleComposer();
  if (event.type === "input") return;
  settleTimers.forEach(clearTimeout);
  settleTimers = [150, 400, 750].map((ms) =>
    window.setTimeout(scheduleComposer, ms),
  );
}

document.addEventListener(
  "pointerdown",
  (event) => {
    const editor = event.target;
    if (
      event.pointerType !== "touch" ||
      !(editor instanceof HTMLTextAreaElement) ||
      !editor.matches(editorSelector) ||
      editor.readOnly ||
      innerWidth > 600 ||
      innerHeight < innerWidth * 1.4 ||
      root.hasAttribute("data-keyboard-assist")
    )
      return;
    if (touch?.editor === editor && touch.resting - innerHeight >= 80) return;
    // Track native shrink/restore without moving the editor solely because it was tapped.
    touch = { editor, width: innerWidth, resting: innerHeight, measured: false,
      settled: false, adjusted: initialHeight(innerWidth, innerHeight) };

  },
  true,
);
for (const type of ["focusin", "focusout", "pointerup", "input"]) {
  document.addEventListener(type, composerFocus);
}
keyboard?.addEventListener("geometrychange", () => {
  const open = !!keyboard?.boundingRect?.height;
  if (!open && (hadKeyboardRect || touch?.settled)) touch = undefined;
  hadKeyboardRect = open;
  settleComposer();
});
// Request keyboard activation inside the trusted click, not from an async callback or a layout effect.
document.addEventListener("click", event => {
  const editor = event.target;
  if (!event.isTrusted || !(editor instanceof HTMLTextAreaElement) || !editor.matches(editorSelector) ||
      editor.readOnly || editor.disabled || !matchMedia("(pointer:coarse)").matches) return;
  if (installedWindow()) {
    // Let the installed browser reveal the native textarea and request its own input method.
    if (document.activeElement !== editor) editor.focus();
    scheduleComposer();
    return;
  }
  if (document.activeElement !== editor) editor.focus({preventScroll:true});
  if (!root.hasAttribute("data-keyboard") || root.hasAttribute("data-keyboard-assist")) {
    try { keyboard?.show?.(); } catch { /* Native focus still works without the optional API. */ }
  }
  scheduleComposer();
}, true);
viewport?.addEventListener("resize", settleComposer);
viewport?.addEventListener("scroll", scheduleComposer);
if (ios) window.addEventListener("scroll", scheduleComposer, { passive: true });
window.addEventListener("resize", settleComposer);
function restoreWindowLayout() {
  if (installedWindow()) { touch = undefined; hadKeyboardRect = false; }
  settleComposer();
  scheduleComposer();
}
window.addEventListener("pageshow", restoreWindowLayout);
window.addEventListener("focus", restoreWindowLayout);
window.addEventListener("hashchange", scheduleComposer);
document.addEventListener("visibilitychange", restoreWindowLayout);
settleComposer();
