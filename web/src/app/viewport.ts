const viewport = window.visualViewport;
const keyboard = (
  navigator as Navigator & {
    virtualKeyboard?: EventTarget & { readonly boundingRect: DOMRect };
  }
).virtualKeyboard;
const root = document.documentElement;
const editorSelector = ".composer textarea";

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

export function closeKeyboard() {
  touch?.editor.blur();
  touch = undefined;
  settleComposer();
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
  if (touch && touch.editor === editor) {
    if (shrinking || innerHeight - edge >= 80) {
      // 一旦原生尺寸生效，就消耗本次触摸。返回键收起键盘即使没失焦也不再补偿。
      touch.measured = true;
    } else if (touch.settled && !touch.measured) {
      visible = Math.min(edge, touch.adjusted);
    }
  }
  const assist = visible < edge;
  root.toggleAttribute("data-keyboard-assist", assist);
  root.toggleAttribute(
    "data-keyboard",
    assist || shrinking || !!rect?.height || height < innerHeight - 1,
  );
  root.style.setProperty("--visible-height", `${visible}px`);
  root.style.setProperty("--visible-top", `${top}px`);
  if (!editor?.matches(editorSelector)) return;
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
    const session: TouchSession = {
      editor,
      width: innerWidth,
      resting: innerHeight,
      measured: false,
      settled: false,
      adjusted: initialHeight(innerWidth, innerHeight),
    };
    touch = session;
    window.setTimeout(() => {
      if (touch !== session) return;
      if (document.activeElement !== editor) touch = undefined;
      else session.settled = true;
      scheduleComposer();
    }, 380);
  },
  true,
);
for (const type of ["focusin", "focusout", "pointerup", "input"]) {
  document.addEventListener(type, composerFocus);
}
keyboard?.addEventListener("geometrychange", settleComposer);
viewport?.addEventListener("resize", settleComposer);
viewport?.addEventListener("scroll", scheduleComposer);
window.addEventListener("resize", settleComposer);
window.addEventListener("pageshow", scheduleComposer);
window.addEventListener("hashchange", scheduleComposer);
document.addEventListener("visibilitychange", settleComposer);
settleComposer();
