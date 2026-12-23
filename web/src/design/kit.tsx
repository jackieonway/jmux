import { useLayoutEffect, useRef, type ReactNode } from "react";
const paths = {
  folder: "M3 6h7l2 2h9v11H3z",
  terminal: "M3 4h18v16H3z M7 9l3 3-3 3m6 0h4",
  code: "M4 4h16v16H4z M10 9l-3 3 3 3m4-6 3 3-3 3",
  pulse: "M2 13h5l3-8 4 14 3-8 2 2h3",
  settings: "M4 7h5m4 0h7M4 17h9m4 0h3M9 4v6h4V4zM13 14v6h4v-6z",
  back: "M20 12H4m7-7-7 7 7 7",
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0m-2 5 6 6",
  refresh: "M19 10a7 7 0 1 0 0 5m0-11v6h-6",
  next: "M9 6l6 6-6 6",
  plus: "M5 12h14M12 5v14",
  shield: "M12 2l8 4v6q0 5-8 10-8-5-8-10V6z M8 12l3 3 5-6",
};
export function Icon({
  name,
  size = 22,
}: {
  name: keyof typeof paths;
  size?: number;
}) {
  return (
    <svg
      aria-hidden
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinejoin="round"
      strokeLinecap="round"
    >
      <path d={paths[name]} />
    </svg>
  );
}
export type Status = "wait" | "run" | "ready" | "error" | "unknown";
const marks = { wait: "!", run: "▶", ready: "✓", error: "×", unknown: "?" };
export function Badge({
  state,
  children,
}: {
  state: Status;
  children: ReactNode;
}) {
  return (
    <span className="badge" data-state={state}>
      <b aria-hidden>{marks[state]}</b> {children}
    </span>
  );
}
export function Panel({
  children,
  close,
  sheet = false,
  className,
  label,
}: {
  children: ReactNode;
  close: () => void;
  sheet?: boolean;
  className?: string;
  label: string;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    const trigger = document.activeElement;
    el.showModal();
    return () => {
      el.close();
      if (trigger instanceof HTMLElement && trigger.isConnected)
        trigger.focus({ preventScroll: true });
    };
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={label}
      className={[sheet && "sheet", className].filter(Boolean).join(" ")}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <section>{children}</section>
    </dialog>
  );
}
