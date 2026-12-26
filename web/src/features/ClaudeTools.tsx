import { useEffect, useState } from "react";
import { read } from "../transport/read";
import type { ModelOptions } from "./Tools";
import type { Goal } from "./GoalBar";

type Row = {
  value?: string;
  model?: string;
  displayName?: string;
  description?: string;
  efforts?: string[];
  resolvedModel?: string;
  gatewayModel?: string;
};
export function useClaudeModels(
  open: boolean,
  current?: string,
  effort?: string,
): ModelOptions {
  const [rows, setRows] = useState<Row[]>([]);
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    if (!open) return;
    const c = new AbortController();
    setLoading(true);
    read<{ models: Row[] }>("/api/jmux/claude/models", c.signal)
      .then((r) => {
        if (!c.signal.aborted) setRows(r.models || []);
      })
      .catch(() => {
        if (!c.signal.aborted) setRows([]);
      })
      .finally(() => {
        if (!c.signal.aborted) setLoading(false);
      });
    return () => c.abort();
  }, [open]);
  const catalog = rows;
  const models = catalog.flatMap((row) => {
    const model = row.value || row.model;
    if (!model || !/^[a-zA-Z0-9][-\w.:\[\]\/]{0,255}$/.test(model)) return [];
    return [
      {
        model,
        gatewayModel: row.gatewayModel,
        displayName: row.displayName,
        description: row.description || row.resolvedModel,
        default: model === "default",
        efforts: row.efforts ?? ["low", "medium", "high", "xhigh", "max"],
      },
    ];
  });
  const match = catalog.find((row) => current && row.value === current)
    ?? catalog.find((row) => current && row.gatewayModel === current)
    ?? catalog.find((row) => current && row.resolvedModel === current);
  return {
    models,
    loading,
    currentModel:
      match?.value ||
      current ||
      models.find((m) => m.default)?.model ||
      models[0]?.model,
    currentEffort: effort,
  };
}

// Claude owns the stop condition. JMux records a pause only after observing /goal clear.
export async function waitForGoal(
  base: string,
  previous: Goal | null | undefined,
  objective: string | undefined,
  signal: AbortSignal,
) {
  for (let i = 0; i < 20; i++) {
    await new Promise((resolve) => setTimeout(resolve, 350));
    const { session, goal } = await read<{ session:{id:string}; goal?: Goal }>(base + "/history", signal);
    if (encodeURIComponent(session?.id) !== base.split("/").at(-1)) throw Error();
    if (
      goal?.event &&
      goal.event !== previous?.event &&
      (objective
        ? goal.objective === objective &&
          ["active", "complete"].includes(goal.status)
        : goal.status === "cleared" && goal.objective === previous?.objective)
    )
      return goal;
  }
  throw Error("Goal not confirmed");
}
