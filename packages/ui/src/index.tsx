import {
  createContext, useCallback, useContext, useEffect, useRef, useState,
  type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode,
  type SelectHTMLAttributes,
} from "react";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";

/* ---------- primitives ---------- */

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "outline";

export function Button({
  variant = "secondary", loading, className = "", children, disabled, ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: ButtonVariant; loading?: boolean }) {
  const justify = /(^|\s)justify-/.test(className) ? "" : "justify-center";
  const base = `tl-focus inline-flex items-center ${justify} gap-2 rounded-lg px-3.5 py-2 text-[13px] font-medium whitespace-nowrap transition-all duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45`;
  const variants: Record<ButtonVariant, string> = {
    primary: "bg-tl-accent text-tl-accent-ink hover:brightness-110",
    secondary: "bg-tl-elevated text-tl-text border border-tl-border hover:border-tl-muted/60",
    outline: "border border-tl-border text-tl-text hover:bg-tl-elevated",
    ghost: "text-tl-muted hover:text-tl-text hover:bg-tl-elevated",
    danger: "bg-tl-danger/15 text-tl-danger border border-tl-danger/40 hover:bg-tl-danger/25",
  };
  return (
    <button className={`${base} ${variants[variant]} ${className}`} disabled={disabled || loading} {...rest}>
      {loading ? <span className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-current border-t-transparent" /> : null}
      {children}
    </button>
  );
}

export function Card({ className = "", children }: { className?: string; children: ReactNode }) {
  return (
    <section className={`rounded-[10px] border border-tl-border bg-tl-card ${className}`}>{children}</section>
  );
}

export function CardHeader({ title, subtitle, action }: { title: string; subtitle?: string; action?: ReactNode }) {
  return (
    <header className="flex items-start justify-between gap-4 border-b border-tl-border px-5 py-4">
      <div>
        <h3 className="text-[14px] font-semibold tracking-tight">{title}</h3>
        {subtitle ? <p className="mt-0.5 text-[12px] text-tl-muted">{subtitle}</p> : null}
      </div>
      {action}
    </header>
  );
}

type BadgeTone = "accent" | "violet" | "warning" | "danger" | "neutral";

export function Badge({ tone = "neutral", children, className = "" }: { tone?: BadgeTone; children: ReactNode; className?: string }) {
  const tones: Record<BadgeTone, string> = {
    accent: "bg-tl-accent/12 text-tl-accent border-tl-accent/35",
    violet: "bg-tl-accent2/12 text-tl-accent2 border-tl-accent2/35",
    warning: "bg-tl-warning/12 text-tl-warning border-tl-warning/35",
    danger: "bg-tl-danger/12 text-tl-danger border-tl-danger/35",
    neutral: "bg-tl-elevated text-tl-muted border-tl-border",
  };
  return (
    <span className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[11px] font-medium whitespace-nowrap ${tones[tone]} ${className}`}>
      {children}
    </span>
  );
}

export function Field({ label, hint, error, children }: { label: string; hint?: string; error?: string; children: ReactNode }) {
  return (
    <label className="block">
      <span className="mb-1.5 block text-[12px] font-medium text-tl-muted">{label}</span>
      {children}
      {error ? (
        <span className="mt-1.5 block text-[12px] text-tl-danger">{error}</span>
      ) : hint ? (
        <span className="mt-1.5 block text-[12px] text-tl-muted">{hint}</span>
      ) : null}
    </label>
  );
}

const inputBase =
  "tl-focus rounded-lg border border-tl-border bg-tl-bg2 px-3 py-2 text-[13px] text-tl-text placeholder:text-tl-muted/70 transition-colors hover:border-tl-muted/50 focus:border-tl-accent/70";

// Full width by default, but an explicit width utility (w-44, min-w-…) wins.
function inputClass(extra?: string): string {
  const hasWidth = /(^|\s)(w-|min-w-|max-w-)/.test(extra ?? "");
  return `${inputBase} ${hasWidth ? "" : "w-full"} ${extra ?? ""}`;
}

export function Input(props: InputHTMLAttributes<HTMLInputElement>) {
  return <input {...props} className={inputClass(props.className)} />;
}

export function Select(props: SelectHTMLAttributes<HTMLSelectElement>) {
  return <select {...props} className={`${inputClass(props.className)} appearance-none pr-8`} />;
}

export function Textarea(props: React.TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...props} className={`${inputClass(props.className)} min-h-20 resize-y`} />;
}

export function Toggle({
  checked, onChange, label, disabled,
}: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`tl-focus relative h-5.5 w-10 shrink-0 rounded-full transition-colors disabled:opacity-40 ${checked ? "bg-tl-accent" : "bg-tl-elevated border border-tl-border"}`}
    >
      <span
        className={`absolute top-0.5 h-4.5 w-4.5 rounded-full bg-white shadow transition-all ${checked ? "left-[20px]" : "left-0.5"}`}
      />
    </button>
  );
}

export function Stat({
  label, value, sub, icon,
}: { label: string; value: ReactNode; sub?: ReactNode; icon?: ReactNode }) {
  return (
    <Card className="px-5 py-4">
      <div className="flex items-center justify-between">
        <p className="text-[11px] font-medium tracking-[0.08em] text-tl-muted uppercase">{label}</p>
        {icon ? <span className="text-tl-muted">{icon}</span> : null}
      </div>
      <p className="tl-num mt-2 text-[24px] leading-none font-semibold tracking-tight">{value}</p>
      {sub ? <p className="mt-2 text-[12px] text-tl-muted">{sub}</p> : null}
    </Card>
  );
}

export function Skeleton({ className = "h-4 w-full" }: { className?: string }) {
  return <div className={`tl-skeleton ${className}`} aria-hidden />;
}

export function EmptyState({ title, body, action }: { title: string; body: string; action?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center px-6 py-14 text-center">
      <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-full border border-tl-border bg-tl-elevated text-tl-muted">
        <Info size={18} />
      </div>
      <p className="text-[14px] font-medium">{title}</p>
      <p className="mt-1 max-w-sm text-[13px] text-tl-muted">{body}</p>
      {action ? <div className="mt-4">{action}</div> : null}
    </div>
  );
}

export function ErrorState({ message, onRetry }: { message: string; onRetry?: () => void }) {
  return (
    <div className="flex flex-col items-center justify-center px-6 py-14 text-center">
      <div className="mb-3 flex h-10 w-10 items-center justify-center rounded-full border border-tl-danger/40 bg-tl-danger/10 text-tl-danger">
        <XCircle size={18} />
      </div>
      <p className="text-[14px] font-medium">Something went wrong</p>
      <p className="mt-1 max-w-md text-[13px] text-tl-muted">{message}</p>
      {onRetry ? (
        <Button className="mt-4" onClick={onRetry}>Retry</Button>
      ) : null}
    </div>
  );
}

export function Pagination({
  page, pageSize, total, onPage,
}: { page: number; pageSize: number; total: number; onPage: (p: number) => void }) {
  const pages = Math.max(1, Math.ceil(total / pageSize));
  if (total === 0) return null;
  return (
    <div className="flex items-center justify-between border-t border-tl-border px-5 py-3 text-[12px] text-tl-muted">
      <span className="tl-num">
        {(page - 1) * pageSize + 1}–{Math.min(total, page * pageSize)} of {total}
      </span>
      <div className="flex items-center gap-1.5">
        <Button variant="ghost" className="px-2 py-1" disabled={page <= 1} onClick={() => onPage(page - 1)}>Prev</Button>
        <span className="tl-num px-1">{page} / {pages}</span>
        <Button variant="ghost" className="px-2 py-1" disabled={page >= pages} onClick={() => onPage(page + 1)}>Next</Button>
      </div>
    </div>
  );
}

/* ---------- overlays ---------- */

function useEscape(onClose: () => void) {
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [onClose]);
}

export function Modal({
  title, subtitle, onClose, children, wide,
}: { title: string; subtitle?: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  useEscape(onClose);
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4" role="dialog" aria-modal="true" aria-label={title}>
      <button aria-label="Close dialog" className="absolute inset-0 bg-black/60 backdrop-blur-[2px]" onClick={onClose} />
      <div className={`tl-modal-enter relative max-h-[88vh] w-full overflow-y-auto rounded-xl border border-tl-border bg-tl-card shadow-tl ${wide ? "max-w-2xl" : "max-w-md"}`}>
        <header className="flex items-start justify-between border-b border-tl-border px-5 py-4">
          <div>
            <h3 className="text-[15px] font-semibold tracking-tight">{title}</h3>
            {subtitle ? <p className="mt-0.5 text-[12px] text-tl-muted">{subtitle}</p> : null}
          </div>
          <Button variant="ghost" className="px-2 py-1" onClick={onClose} aria-label="Close"><X size={16} /></Button>
        </header>
        <div className="px-5 py-4">{children}</div>
      </div>
    </div>
  );
}

export function ConfirmDialog({
  title, body, confirmLabel, danger, loading, onConfirm, onClose,
}: {
  title: string; body: string; confirmLabel: string; danger?: boolean; loading?: boolean;
  onConfirm: () => void; onClose: () => void;
}) {
  return (
    <Modal title={title} onClose={onClose}>
      <p className="text-[13px] leading-relaxed text-tl-muted">{body}</p>
      <div className="mt-5 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant={danger ? "danger" : "primary"} loading={loading} onClick={onConfirm}>{confirmLabel}</Button>
      </div>
    </Modal>
  );
}

export function Drawer({
  title, subtitle, onClose, children,
}: { title: string; subtitle?: string; onClose: () => void; children: ReactNode }) {
  useEscape(onClose);
  return (
    <div className="fixed inset-0 z-50" role="dialog" aria-modal="true" aria-label={title}>
      <button aria-label="Close panel" className="absolute inset-0 bg-black/50" onClick={onClose} />
      <aside className="tl-drawer-enter absolute top-0 right-0 flex h-full w-full max-w-md flex-col border-l border-tl-border bg-tl-card shadow-tl">
        <header className="flex items-start justify-between border-b border-tl-border px-5 py-4">
          <div>
            <h3 className="text-[15px] font-semibold tracking-tight">{title}</h3>
            {subtitle ? <p className="mt-0.5 text-[12px] text-tl-muted">{subtitle}</p> : null}
          </div>
          <Button variant="ghost" className="px-2 py-1" onClick={onClose} aria-label="Close"><X size={16} /></Button>
        </header>
        <div className="flex-1 overflow-y-auto px-5 py-4">{children}</div>
      </aside>
    </div>
  );
}

/* ---------- toasts ---------- */

interface Toast {
  id: number;
  kind: "success" | "error" | "info" | "warning";
  title: string;
  body?: string;
}

const ToastContext = createContext<(kind: Toast["kind"], title: string, body?: string) => void>(() => {});

export function useToast() {
  return useContext(ToastContext);
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const counter = useRef(0);
  const push = useCallback((kind: Toast["kind"], title: string, body?: string) => {
    counter.current += 1;
    const id = counter.current;
    setToasts((t) => [...t.slice(-4), { id, kind, title, body }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 5200);
  }, []);
  const icons = {
    success: <CheckCircle2 size={16} className="text-tl-accent" />,
    error: <XCircle size={16} className="text-tl-danger" />,
    warning: <AlertTriangle size={16} className="text-tl-warning" />,
    info: <Info size={16} className="text-tl-accent2" />,
  };
  return (
    <ToastContext.Provider value={push}>
      {children}
      <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-80 flex-col gap-2" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className="tl-toast-enter pointer-events-auto flex gap-2.5 rounded-[10px] border border-tl-border bg-tl-elevated px-3.5 py-3 shadow-tl">
            <span className="mt-0.5 shrink-0">{icons[t.kind]}</span>
            <div className="min-w-0">
              <p className="text-[13px] font-medium">{t.title}</p>
              {t.body ? <p className="mt-0.5 text-[12px] leading-relaxed text-tl-muted">{t.body}</p> : null}
            </div>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

/* ---------- data table ---------- */

export interface Column<T> {
  key: string;
  header: string;
  render: (row: T) => ReactNode;
  sortable?: boolean;
  className?: string;
}

export function DataTable<T>({
  columns, rows, rowKey, sortKey, sortDir, onSort, onRowClick, emptyTitle, emptyBody,
}: {
  columns: Column<T>[];
  rows: T[];
  rowKey: (row: T) => string;
  sortKey?: string;
  sortDir?: "asc" | "desc";
  onSort?: (key: string) => void;
  onRowClick?: (row: T) => void;
  emptyTitle: string;
  emptyBody: string;
}) {
  if (rows.length === 0) return <EmptyState title={emptyTitle} body={emptyBody} />;
  return (
    <div className="overflow-x-auto">
      <table className="w-full min-w-[640px] text-left text-[13px]">
        <thead>
          <tr className="border-b border-tl-border">
            {columns.map((c) => (
              <th key={c.key} className={`px-5 py-3 text-[11px] font-medium tracking-[0.07em] text-tl-muted uppercase ${c.className ?? ""}`}>
                {c.sortable && onSort ? (
                  <button className="tl-focus inline-flex items-center gap-1 hover:text-tl-text" onClick={() => onSort(c.key)}>
                    {c.header}
                    {sortKey === c.key ? <span aria-hidden>{sortDir === "asc" ? "↑" : "↓"}</span> : null}
                  </button>
                ) : (
                  c.header
                )}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr
              key={rowKey(row)}
              onClick={onRowClick ? () => onRowClick(row) : undefined}
              className={`border-b border-tl-border/60 transition-colors last:border-0 hover:bg-tl-elevated/60 ${onRowClick ? "cursor-pointer" : ""}`}
            >
              {columns.map((c) => (
                <td key={c.key} className={`px-5 py-3.5 align-middle ${c.className ?? ""}`}>{c.render(row)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/* ---------- chart ---------- */

export function ActivityChart({
  data, height = 180,
}: { data: { label: string; runs: number; volume: number }[]; height?: number }) {
  const [hover, setHover] = useState<number | null>(null);
  const max = Math.max(1, ...data.map((d) => d.runs));
  const w = 720;
  const pad = 28;
  const innerW = w - pad * 2;
  const innerH = height - 36;
  const step = data.length > 1 ? innerW / (data.length - 1) : innerW;
  const points = data.map((d, i) => ({
    x: pad + i * step,
    y: 12 + innerH - (d.runs / max) * innerH,
    ...d,
  }));
  const line = points.map((p) => `${p.x},${p.y}`).join(" ");
  const area = `${pad},${12 + innerH} ${line} ${pad + (data.length - 1) * step},${12 + innerH}`;
  const active = hover !== null ? points[hover] : undefined;
  return (
    <div className="relative">
      <svg viewBox={`0 0 ${w} ${height}`} className="w-full" role="img" aria-label="Simulation activity chart"
        onMouseLeave={() => setHover(null)}>
        {[0.25, 0.5, 0.75, 1].map((f) => (
          <line key={f} x1={pad} x2={w - pad} y1={12 + innerH * (1 - f)} y2={12 + innerH * (1 - f)}
            stroke="var(--tl-border)" strokeDasharray="3 4" strokeWidth="1" />
        ))}
        <polygon points={area} fill="color-mix(in srgb, var(--tl-accent) 14%, transparent)" />
        <polyline points={line} fill="none" stroke="var(--tl-accent)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
        {points.map((p, i) => (
          <g key={i}>
            <rect x={p.x - step / 2} y={0} width={step} height={height - 20} fill="transparent"
              onMouseEnter={() => setHover(i)} />
            {hover === i ? <circle cx={p.x} cy={p.y} r="4" fill="var(--tl-accent)" stroke="var(--tl-bg)" strokeWidth="2" /> : null}
          </g>
        ))}
        {points.filter((_, i) => i % Math.ceil(data.length / 7 || 1) === 0).map((p, i) => (
          <text key={i} x={p.x} y={height - 4} textAnchor="middle" fontSize="10" fill="var(--tl-text-2)">{p.label}</text>
        ))}
      </svg>
      {active ? (
        <div className="pointer-events-none absolute top-1 left-1/2 -translate-x-1/2 rounded-lg border border-tl-border bg-tl-elevated px-3 py-1.5 text-[12px] shadow-tl">
          <span className="font-medium">{active.label}</span>{" "}
          <span className="tl-num text-tl-muted">{active.runs} runs · {active.volume.toLocaleString()} simulated USDT</span>
        </div>
      ) : null}
    </div>
  );
}
