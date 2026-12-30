import { useLayoutEffect, useRef, type ReactNode } from "react";
const paths = {
  claude: "M12 2v20M2 12h20M7 3.34l10 17.32M3.34 7l17.32 10M3.34 17L20.66 7M7 20.66L17 3.34",
  more: "M12 5h.01M12 12h.01M12 19h.01",
  archive: "M4 9v11h16V9M3 4h18v5H3zM9 13h6",
  restore: "M4 11V5h6M4 11l4-4a8 8 0 1 1 0 11",
  pause: "M21.5 12a9.5 9.5 0 1 1-19 0 9.5 9.5 0 1 1 19 0M10 9.5v5m4-5v5",
  resume: "M21.5 12a9.5 9.5 0 1 1-19 0 9.5 9.5 0 1 1 19 0M10 8.5l5.5 3.5-5.5 3.5z",
  edit: "M3 21l1-6L15 4a3.5 3.5 0 0 1 5 5L9 20zM13 6l5 5",
  compose: "M11 4H5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2v-6m-10 1 2-4 7-7 3 3-7 7-5 1z",
  monitor: "M2 3h20v13H2zM12 16v4m-5 1h10",
  link: "M10 13l4-4m-6 7-1 1a3 3 0 0 1-4-4l4-4a3 3 0 0 1 4 0m2-1 1-1a3 3 0 0 1 4 4l-4 4a3 3 0 0 1-4 0",
  trash: "M4 6h16M9 3h6M6 6l1 14h10l1-14m-8 4v6m4-6v6",
  folder: "M3 6h7l2 2h9v11H3z",
  changes: "M5 3h10l4 4v14H5zM14 3v5h5M8 12h6m-3-3v6m-3 3h7",
  phone: "M7 3h10a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zm4 15h2",
  terminal: "M3 4h18v16H3z M7 9l3 3-3 3m6 0h4",
  code: "M4 4h16v16H4z M10 9l-3 3 3 3m4-6 3 3-3 3",
  pulse: "M2 13h5l3-8 4 14 3-8 2 2h3",
  settings: "M4 7h5m4 0h7M4 17h9m4 0h3M9 4v6h4V4zM13 14v6h4v-6z",
  profile: "M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0zM4 21v-2a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v2z",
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
