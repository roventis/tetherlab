import {
  cloneElement, createContext, isValidElement, useCallback, useContext, useEffect, useId, useRef, useState,
  type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode,
  type SelectHTMLAttributes, type TextareaHTMLAttributes,
} from "react";
import { AlertTriangle, CheckCircle2, Eye, EyeOff, Info, X, XCircle } from "lucide-react";
import {
  Badge as DesignBadge,
  Button as DesignButton,
  Card as DesignCard,
  EmptyState as DesignEmptyState,
  ErrorState as DesignErrorState,
  Field as DesignField,
  IconButton,
  Input as DesignInput,
  LoadingState,
  Select as DesignSelect,
  StatCard,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeaderCell,
  TableWrapper,
  Textarea as DesignTextarea,
  badgeClasses,
  buttonClasses,
  buttonSizeClasses,
  cardClasses,
  cn,
  feedbackClasses,
  focusClass,
  inputClasses,
} from "@tetherlab/design-system";

/*
 * Desktop-local compatibility layer for the pre-Phase-3 page API.
 * It contains no design tokens of its own: every visual class comes from
 * @tetherlab/design-system, preserving the design language
 * while allowing feature logic/API calls to remain unchanged.
 */

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "outline";

export function Button({
  variant = "secondary", loading, className, children, disabled, type = "button", size = "small", ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: ButtonVariant;
  loading?: boolean;
  size?: keyof typeof buttonSizeClasses;
}) {
  const designVariant = variant === "primary" ? "primary" : variant === "ghost" ? "ghost" : variant === "danger" ? "error" : "secondary";
  return (
    <DesignButton
      type={type}
      variant={designVariant}
      size={size}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      className={cn("inline-flex min-h-10 items-center justify-center gap-2", className)}
      {...rest}
    >
      {loading ? <span className="h-3.5 w-3.5 animate-spin rounded-full border-2 border-current border-t-transparent" aria-hidden /> : null}
      {children}
    </DesignButton>
  );
}

export function Card({ className, children }: { className?: string; children: ReactNode }) {
  return <DesignCard className={cn("min-w-0", className)}>{children}</DesignCard>;
}

export function CardHeader({ title, subtitle, action }: { title: string; subtitle?: string; action?: ReactNode }) {
  return (
    <header className="flex flex-wrap items-start justify-between gap-4 border-b border-border px-5 py-4">
      <div>
        <h3 className="font-display text-lg font-semibold text-text-primary">{title}</h3>
        {subtitle ? <p className="mt-1 text-sm text-text-secondary">{subtitle}</p> : null}
      </div>
      {action}
    </header>
  );
}

type BadgeTone = "accent" | "violet" | "warning" | "danger" | "neutral";

export function Badge({ tone = "neutral", children, className }: { tone?: BadgeTone; children: ReactNode; className?: string }) {
  const toneClass = {
    accent: "text-success",
    violet: "text-info",
    warning: "text-warning",
    danger: "text-error",
    neutral: "text-text-secondary",
  }[tone];
  return (
    <DesignBadge variant={tone === "warning" ? "warning" : "status"} className={cn("inline-flex items-center gap-1 whitespace-nowrap", toneClass, className)}>
      {children}
    </DesignBadge>
  );
}

export function Field({ label, hint, error, children }: { label: string; hint?: string; error?: string; children: ReactNode }) {
  const generatedId = useId();
  const child = isValidElement<{ id?: string }>(children)
    ? cloneElement(children, { id: children.props.id ?? generatedId })
    : children;
  const htmlFor = isValidElement<{ id?: string }>(children) ? children.props.id ?? generatedId : undefined;
  return (
    <DesignField label={label} htmlFor={htmlFor} hint={hint} error={error}>
      {child}
    </DesignField>
  );
}

function widthClass(extra?: string): string {
  return /(^|\s)(w-|min-w-|max-w-)/.test(extra ?? "") ? "" : "w-full";
}

export function Input({ className, ...props }: InputHTMLAttributes<HTMLInputElement>) {
  return <DesignInput variant="background" className={cn(widthClass(className), className)} {...props} />;
}

/** Password field with show/hide toggle (44px target, labelled). */
export function PasswordInput({ className, ...props }: InputHTMLAttributes<HTMLInputElement>) {
  const [revealed, setRevealed] = useState(false);
  return (
    <span className="relative block">
      <DesignInput
        variant="background"
        {...props}
        type={revealed ? "text" : "password"}
        className={cn(widthClass(className), "min-h-12 pr-12 text-base", className)}
      />
      <button
        type="button"
        aria-label={revealed ? "Hide password" : "Show password"}
        aria-pressed={revealed}
        onClick={() => setRevealed((v) => !v)}
        className={cn("absolute inset-y-0 right-0 flex w-11 items-center justify-center text-text-secondary hover:text-text-primary", focusClass)}
      >
        {revealed ? <EyeOff className="h-5 w-5" aria-hidden /> : <Eye className="h-5 w-5" aria-hidden />}
      </button>
    </span>
  );
}

export function Select({ className, children, ...props }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <DesignSelect variant="background" className={cn(widthClass(className), className)} {...props}>
      {children}
    </DesignSelect>
  );
}

export function Textarea({ className, ...props }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <DesignTextarea variant="background" className={cn("min-h-20 resize-y", widthClass(className), className)} {...props} />;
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
      className={cn(
        "relative h-6 w-11 shrink-0 rounded-full border border-border transition-colors disabled:opacity-50",
        checked ? "bg-accent" : "bg-surface-elevated",
        focusClass,
      )}
    >
      <span className={cn("absolute top-0.5 h-4 w-4 rounded-full bg-surface shadow transition-all", checked ? "left-[24px]" : "left-0.5")} />
    </button>
  );
}

export function Stat({
  label, value, sub, icon,
}: { label: string; value: ReactNode; sub?: ReactNode; icon?: ReactNode }) {
  return (
    <div className="relative">
      <StatCard label={label} value={value} detail={sub} accountPadding className="h-full pr-10" />
      {icon ? <span className="absolute top-5 right-5 text-text-secondary" aria-hidden>{icon}</span> : null}
    </div>
  );
}

export function Skeleton({ className = "h-4 w-full" }: { className?: string }) {
  return <div className={cn("animate-pulse rounded-md bg-surface-elevated", className)} aria-hidden />;
}

export function EmptyState({ title, body, action }: { title: string; body: string; action?: ReactNode }) {
  return <DesignEmptyState title={title} description={body} action={action} compact className="border-0" />;
}

export function ErrorState({ message, onRetry }: { message: string; onRetry?: () => void }) {
  return (
    <DesignErrorState
      message={message}
      action={onRetry ? <Button onClick={onRetry}>Retry</Button> : undefined}
    />
  );
}

export function Pagination({
  page, pageSize, total, onPage,
}: { page: number; pageSize: number; total: number; onPage: (p: number) => void }) {
  const pages = Math.max(1, Math.ceil(total / pageSize));
  if (total === 0) return null;
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-t border-border px-5 py-3 text-sm text-text-secondary">
      <span className="font-mono">
        {(page - 1) * pageSize + 1}–{Math.min(total, page * pageSize)} of {total}
      </span>
      <div className="flex items-center gap-2">
        <Button variant="ghost" size="compact" disabled={page <= 1} onClick={() => onPage(page - 1)}>Prev</Button>
        <span className="font-mono">{page} / {pages}</span>
        <Button variant="ghost" size="compact" disabled={page >= pages} onClick={() => onPage(page + 1)}>Next</Button>
      </div>
    </div>
  );
}

function useDialog(onClose: () => void) {
  const panelRef = useRef<HTMLDivElement>(null);
  // Latest onClose in a ref: callers pass inline arrows, so depending on
  // onClose re-ran this effect on EVERY render (each keystroke) and the
  // initial-focus call yanked focus back to the first field (v0.1.23 fix).
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  useEffect(() => {
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const panel = panelRef.current;
    panel?.querySelector<HTMLElement>("input, select, textarea, button:not([aria-label='Close'])")?.focus();
    const handler = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onCloseRef.current();
        return;
      }
      if (event.key !== "Tab" || !panel) return;
      const focusable = [...panel.querySelectorAll<HTMLElement>("a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled])")]
        .filter((element) => element.offsetParent !== null);
      if (!focusable.length) return;
      const first = focusable[0]!;
      const last = focusable[focusable.length - 1]!;
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", handler);
    return () => {
      document.removeEventListener("keydown", handler);
      previous?.focus();
    };
  }, []);
  return panelRef;
}

export function Modal({
  title, subtitle, onClose, children, wide,
}: { title: string; subtitle?: string; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const panelRef = useDialog(onClose);
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4" role="dialog" aria-modal="true" aria-label={title}>
      <button aria-label="Close dialog" className="absolute inset-0 bg-primary/60" onClick={onClose} />
      <div ref={panelRef} className={cn(cardClasses.default, "relative max-h-[88vh] w-full overflow-y-auto shadow-lg", wide ? "max-w-2xl" : "max-w-md")}>
        <header className="flex items-start justify-between gap-4 border-b border-border px-5 py-4">
          <div>
            <h3 className="font-display text-lg font-semibold text-text-primary">{title}</h3>
            {subtitle ? <p className="mt-1 text-sm text-text-secondary">{subtitle}</p> : null}
          </div>
          <IconButton variant="plain" onClick={onClose} aria-label="Close"><X className="h-5 w-5" /></IconButton>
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
      <p className="text-sm leading-relaxed text-text-secondary">{body}</p>
      <div className="mt-6 flex justify-end gap-2">
        <Button onClick={onClose}>Cancel</Button>
        <Button variant={danger ? "danger" : "primary"} loading={loading} onClick={onConfirm}>{confirmLabel}</Button>
      </div>
    </Modal>
  );
}

export function Drawer({
  title, subtitle, onClose, children,
}: { title: string; subtitle?: string; onClose: () => void; children: ReactNode }) {
  const panelRef = useDialog(onClose);
  return (
    <div className="fixed inset-0 z-50" role="dialog" aria-modal="true" aria-label={title}>
      <button aria-label="Close panel" className="absolute inset-0 bg-primary/50" onClick={onClose} />
      <aside ref={panelRef} className="absolute top-0 right-0 flex h-full w-full max-w-md flex-col border-l border-border bg-surface shadow-lg">
        <header className="flex items-start justify-between gap-4 border-b border-border px-5 py-4">
          <div>
            <h3 className="font-display text-lg font-semibold text-text-primary">{title}</h3>
            {subtitle ? <p className="mt-1 font-mono text-xs text-text-secondary">{subtitle}</p> : null}
          </div>
          <IconButton variant="plain" onClick={onClose} aria-label="Close"><X className="h-5 w-5" /></IconButton>
        </header>
        <div className="flex-1 overflow-y-auto px-5 py-4">{children}</div>
      </aside>
    </div>
  );
}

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
    setToasts((current) => [...current.slice(-4), { id, kind, title, body }]);
    window.setTimeout(() => setToasts((current) => current.filter((toast) => toast.id !== id)), 5200);
  }, []);
  const icons = {
    success: <CheckCircle2 className="h-5 w-5 text-success" />,
    error: <XCircle className="h-5 w-5 text-error" />,
    warning: <AlertTriangle className="h-5 w-5 text-warning" />,
    info: <Info className="h-5 w-5 text-info" />,
  };
  return (
    <ToastContext.Provider value={push}>
      {children}
      <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-[min(20rem,calc(100vw-2rem))] flex-col gap-2" aria-live="polite">
        {toasts.map((toast) => (
          <div key={toast.id} className={cn(cardClasses.compact, "pointer-events-auto flex gap-3 shadow-lg")}>
            <span className="mt-0.5 shrink-0">{icons[toast.kind]}</span>
            <div className="min-w-0">
              <p className="text-sm font-semibold text-text-primary">{toast.title}</p>
              {toast.body ? <p className="mt-1 text-sm leading-relaxed text-text-secondary">{toast.body}</p> : null}
            </div>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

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
    <TableWrapper className="rounded-none border-0">
      <Table className="min-w-[560px]">
        <TableHead>
          <tr>
            {columns.map((column) => (
              <TableHeaderCell key={column.key} className={column.className}>
                {column.sortable && onSort ? (
                  <button
                    type="button"
                    className={cn("inline-flex items-center gap-1 hover:text-text-primary", focusClass)}
                    onClick={() => onSort(column.key)}
                    aria-label={`Sort by ${column.header}`}
                  >
                    {column.header}
                    {sortKey === column.key ? <span aria-hidden>{sortDir === "asc" ? "↑" : "↓"}</span> : null}
                  </button>
                ) : column.header}
              </TableHeaderCell>
            ))}
          </tr>
        </TableHead>
        <TableBody>
          {rows.map((row) => (
            <tr
              key={rowKey(row)}
              onClick={onRowClick ? () => onRowClick(row) : undefined}
              onKeyDown={onRowClick ? (event) => {
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  onRowClick(row);
                }
              } : undefined}
              tabIndex={onRowClick ? 0 : undefined}
              className={cn("transition-colors hover:bg-surface-elevated", onRowClick && "cursor-pointer")}
            >
              {columns.map((column) => (
                <TableCell key={column.key} className={column.className}>{column.render(row)}</TableCell>
              ))}
            </tr>
          ))}
        </TableBody>
      </Table>
    </TableWrapper>
  );
}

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
  const area = `${pad},${12 + innerH} ${line} ${pad + Math.max(0, data.length - 1) * step},${12 + innerH}`;
  const active = hover !== null ? points[hover] : undefined;
  if (data.every((d) => d.runs === 0)) {
    return (
      <div className="flex h-[180px] flex-col items-center justify-center gap-1 text-center">
        <p className="text-sm font-medium text-text-primary">No runs yet</p>
        <p className="text-xs text-text-secondary">Your activity chart appears after your first run.</p>
      </div>
    );
  }
  return (
    <div className="relative">
      <svg
        viewBox={`0 0 ${w} ${height}`}
        className="w-full"
        role="img"
        aria-label="Activity chart"
        onMouseLeave={() => setHover(null)}
      >
        {[0.25, 0.5, 0.75, 1].map((f) => (
          <line key={f} x1={pad} x2={w - pad} y1={12 + innerH * (1 - f)} y2={12 + innerH * (1 - f)} stroke="var(--border)" strokeDasharray="3 4" strokeWidth="1" />
        ))}
        <polygon points={area} fill="color-mix(in srgb, var(--accent) 14%, transparent)" />
        <polyline points={line} fill="none" stroke="var(--accent)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />
        {points.map((p, i) => (
          <g key={i}>
            <rect x={p.x - step / 2} y={0} width={step} height={height - 20} fill="transparent" onMouseEnter={() => setHover(i)} />
            {hover === i ? <circle cx={p.x} cy={p.y} r="4" fill="var(--accent)" stroke="var(--surface)" strokeWidth="2" /> : null}
          </g>
        ))}
        {points.filter((_, i) => i % Math.ceil(data.length / 7 || 1) === 0).map((p, i) => (
          <text key={i} x={p.x} y={height - 4} textAnchor="middle" fontSize="10" fill="var(--text-secondary)">{p.label}</text>
        ))}
      </svg>
      {active ? (
        <div className={cn(cardClasses.compact, "pointer-events-none absolute top-1 left-1/2 -translate-x-1/2 px-3 py-1.5 text-sm shadow-lg")}>
          <span className="font-semibold">{active.label}</span>{" "}
          <span className="font-mono text-text-secondary">{active.runs} runs · {active.volume.toLocaleString()} USDT</span>
        </div>
      ) : null}
    </div>
  );
}

export { LoadingState };
export const designClassProof = { badgeClasses, buttonClasses, buttonSizeClasses, feedbackClasses, inputClasses };
