import type { Translate } from "../app/shell";
import { adjustKeyboard, closeKeyboard, enableKeyboardAssist } from "../app/viewport";

export function KeyboardAssist({ t }: { t: Translate }) {
  return (
    <><button type="button" className="keyboard-help" onPointerDown={e => e.preventDefault()} onClick={enableKeyboardAssist}>{t("键盘遮挡？手动避让", "Keyboard covering input? Adjust")}</button>
    <div className="keyboard-assist" onPointerDown={(e) => e.preventDefault()}>
      <span>{t("键盘避让", "Keyboard spacing")}</span>
      <button type="button" onClick={() => adjustKeyboard(-24)}>
        {t("上移", "Up")}
      </button>
      <button type="button" onClick={() => adjustKeyboard(24)}>
        {t("下移", "Down")}
      </button>
      <button type="button" onClick={closeKeyboard}>
        {t("收起键盘", "Dismiss")}
      </button>
    </div></>
  );
}
