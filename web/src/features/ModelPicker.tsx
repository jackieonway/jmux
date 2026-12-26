import { useEffect, useState } from "react";
import { Icon } from "../design/kit";
import type { Translate } from "../app/shell";
import type { Extras } from "./input";
import type { ModelOptions } from "./Tools";

const effortLabels: Record<string,[string,string]> = {
  max:["最高","Max"], ultra:["Ultra","Ultra"],
  minimal:["最低", "Minimal"], low:["低", "Low"], medium:["中", "Medium"],
  high:["高", "High"], xhigh:["超高", "Extra high"],
};
export function ModelPicker({ t, options, model, effort, running, select, close }: {
  t: Translate; options?: ModelOptions; model?: string; effort?: string; running: boolean;
  select: (part: Extras) => void; close: () => void;
}) {
  useEffect(() => {
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); close(); } };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [close]);
  const models = options?.models ?? [];
  const [query, setQuery] = useState("");
  const filter = query.trim().toLowerCase();
  const searchable = models.length > 10 || !!query;
  const visible = filter ? models.filter(row =>
    [row.displayName, row.model, row.description].some(field => field?.toLowerCase().includes(filter))
  ) : models;
  const current = options?.currentModel || models.find(row => row.default)?.model;
  const selected = models.find(row => row.model === (model || current));
  const level = effort || (!model ? options?.currentEffort : undefined) || selected?.defaultEffort;
  return <section className="model-picker" aria-label={t("选择模型", "Choose model")}>
    <div className="model-picker-head"><Icon name="code" size={17} /><h2>{t("选择模型", "Choose model")}{models.length > 0 && ` (${models.length})`}</h2>
      {model && <button type="button" onClick={() => select({model:"",effort:""})}>{t("沿用当前", "Use current")}</button>}
      <button type="button" aria-label={t("关闭", "Close")} onClick={close}>×</button>
    </div>
    {searchable && <input type="search" className="model-search" aria-label={t("搜索模型", "Search models")}
      placeholder={t("搜索模型名称或 ID", "Search model names or IDs")} value={query}
      autoComplete="off" onChange={event => setQuery(event.target.value)}
      onKeyDown={event => { if (event.key === "Enter") event.preventDefault(); }} />}
    <div className="model-picker-list" role="group" aria-label={t("可用模型", "Available models")}>
      {visible.map(row => <button key={row.model} type="button" aria-pressed={selected?.model === row.model}
        onClick={() => { if (selected?.model !== row.model) select({model:row.model,effort:""}); }}>
        <span><strong>{row.displayName || row.model}</strong>{row.default && <small className="model-default">{t("默认模型", "Default model")}</small>}
          <small className="model-description">{row.description || row.model}</small></span>
        {row.model === selected?.model && <span className="model-check" aria-hidden="true">✓</span>}
      </button>)}
      {!!models.length && !visible.length && <p role="status">{t("没有匹配的模型", "No matching models")}</p>}
      {!models.length && <p role="status">{options?.loading ? t("正在读取模型…", "Loading models…") : t("模型列表暂不可用，请检查服务的 CLI 路径和配置。", "Model list unavailable. Check service CLI paths and settings.")}</p>}
    </div>
    <div className="model-picker-effort">
      <span>{t("思考强度", "Reasoning effort")}</span>
      <div role="group" aria-label={t("思考强度", "Reasoning effort")}>
        {selected?.efforts.map(value => <button key={value} type="button" aria-pressed={level === value}
          onClick={() => select({model:selected.model,effort:value})}>{effortLabels[value] ? t(...effortLabels[value]) : value}</button>)}
        {!selected?.efforts.includes("ultra") && <button type="button" disabled title={t("当前模型未提供 Ultra", "Ultra unavailable")}>Ultra</button>}
        {!selected?.efforts.length && <small>{t("此模型未提供可选强度", "No selectable effort for this model")}</small>}
      </div>
      {running && <small>{t("可预先选择下一轮；不会改变正在运行的这一轮。", "Changes apply to the next turn, not the running turn.")}</small>}
    </div>
  </section>;
}
