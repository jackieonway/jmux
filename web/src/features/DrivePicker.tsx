import type { Translate } from "../app/shell";
import { Icon } from "../design/kit";

export const drive = (path: string) => /^[a-z]:([\\/]|$)/i.test(path) ? path[0].toUpperCase() + ":\\" : "";

export function DrivePicker<R extends {path:string}>({roots,drives,t,select,partial,loading,error}:{
  roots:R[]; drives?:string[]; t:Translate; select:(root:R)=>void; partial:(letter:string)=>void;
  loading?:boolean; error?:React.ReactNode;
}) {
  const letters = Array.from(new Set([...(Array.isArray(drives) ? drives : []), ...roots.map(r => r.path)]
    .filter(p => typeof p === "string").map(drive).filter(Boolean))).sort();
  return <>
    <h3>{t("选择盘符", "Select a drive")}</h3>
    {loading && <p role="status">{t("正在读取盘符…", "Loading drives…")}</p>}
    {error}
    <div className="workspace-results directory-drives">
      {letters.map(letter => {
        const authorized = roots.filter(r => drive(r.path) === letter);
        const full = authorized.find(r => r.path.length === 3);
        return <button type="button" key={letter} aria-label={letter} disabled={!authorized.length}
          onClick={() => full ? select(full) : partial(letter)}>
          <Icon name="folder" size={19}/><span>{letter}</span>
          <small>{full ? t("可访问", "Available") : authorized.length ? t("部分授权", "Limited") : t("未授权", "Not authorized")}</small>
          {authorized.length > 0 && <Icon name="next" size={16}/>}
        </button>;
      })}
    </div>
    {!letters.length && !loading && !error && <p role="alert">{t("没有可用的盘符。", "No available drives.")}</p>}
  </>;
}
