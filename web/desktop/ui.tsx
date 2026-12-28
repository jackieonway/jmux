import type { ReactNode } from "react";
import {
  Tablet,
  Smartphone,
  Terminal,
  ChevronRight,
  type LucideIcon,
} from "lucide-react";
export function IconButton({
  icon: I,
  label,
  action,
  className = "",
}: {
  icon: LucideIcon;
  label: string;
  action: () => void;
  className?: string;
}) {
  return (
    <button
      title={label}
      aria-label={label}
      className={"icon " + className}
      onClick={action}
    >
      <I size={17} />
    </button>
  );
}
export function Tag({
  children,
  live = false,
}: {
  children: ReactNode;
  live?: boolean;
}) {
  return (
    <span className={"tag " + (live ? "live" : "")}>
      <i />
      {children}
    </span>
  );
}
export function Toggle({
  on,
  click,
  title,
  disabled,
}: {
  on: boolean;
  click: () => void;
  title: string;
  disabled?: boolean;
}) {
  return (
    <button
      role="switch"
      aria-label={title}
      aria-checked={on}
      disabled={disabled}
      onClick={click}
      className="switch"
    >
      <i />
    </button>
  );
}
export function Row({
  name,
  desc,
  children,
}: {
  name: string;
  desc?: string;
  children?: ReactNode;
}) {
  return (
    <div className="row flex items-center justify-between gap-5">
      <div>
        <b>{name}</b>
        {desc && <p>{desc}</p>}
      </div>
      {children}
    </div>
  );
}
export function Title({
  children,
  link,
  click,
}: {
  children: ReactNode;
  link?: string;
  click?: () => void;
}) {
  return (
    <div className="sectionTitle flex items-center justify-between">
      <h2>{children}</h2>
      {link && (
        <button className="textlink" onClick={click}>
          {link}
          <ChevronRight size={15} />
        </button>
      )}
    </div>
  );
}
export function DeviceGlyph({ tablet = false }) {
  const I = tablet ? Tablet : Smartphone;
  return (
    <div className={"device " + (tablet ? "tablet" : "")}>
      <I size={23} />
    </div>
  );
}
export function Agent({ type }: { type: number }) {
  return (
    <div className={"agent a" + type}>
      {type === 0 ? (
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none">
          <path
            d="M4 5C8 2 16 2 20 5C22 8 22 16 20 19C16 22 8 22 4 19C2 16 2 8 4 5Z"
            stroke="currentColor"
            strokeWidth="1.75"
          />
          <path
            d="m7 9 3 3-3 3m5 0h5"
            stroke="currentColor"
            strokeWidth="1.9"
            strokeLinecap="round"
          />
        </svg>
      ) : type === 1 ? (
        <svg width="23" height="23" viewBox="0 0 24 24">
          {Array.from({ length: 12 }, (_, i) => (
            <path
              key={i}
              transform={"rotate(" + i * 30 + " 12 12)"}
              d={"M11 12 10 " + (i % 3 ? 1 : 2) + " 13 1 12.5 12Z"}
              fill="currentColor"
            />
          ))}
        </svg>
      ) : (
        <Terminal size={22} />
      )}
    </div>
  );
}
