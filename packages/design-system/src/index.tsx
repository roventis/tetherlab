import {
  useEffect,
  useRef,
  useState,
  type AnchorHTMLAttributes,
  type ButtonHTMLAttributes,
  type FormHTMLAttributes,
  type HTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
  type TableHTMLAttributes,
  type TdHTMLAttributes,
  type TextareaHTMLAttributes,
  type ThHTMLAttributes,
} from "react";
import { Menu, X } from "lucide-react";
import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";
import {
  badgeClasses,
  bodyTextClass,
  buttonClasses,
  buttonSizeClasses,
  cardClasses,
  cardTitleClass,
  checkboxClass,
  containerClass,
  eyebrowClass,
  feedbackClasses,
  fieldLabelClasses,
  focusClass,
  footerClasses,
  iconButtonClasses,
  inputClasses,
  navigationClasses,
  pageTitleClass,
  sectionTitleClass,
  stateClasses,
  tableClasses,
} from "./classes";

export * from "./classes";
export * from "./tokens";
export {
  Check,
  Copy,
  ExternalLink,
  Menu,
  Minus,
  Plus,
  Search,
  Trash2,
  X,
} from "lucide-react";

/** Verbatim utility from original src/lib/utils.ts. */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function Container({
  className,
  ...props
}: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn(containerClass, className)} {...props} />;
}

export function Eyebrow({
  className,
  ...props
}: HTMLAttributes<HTMLParagraphElement>) {
  return <p className={cn(eyebrowClass, className)} {...props} />;
}

export function PageHeader({
  eyebrow,
  title,
  description,
  action,
  titleSize = "page",
  className,
}: {
  eyebrow?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  titleSize?: "page" | "section" | "card";
  className?: string;
}) {
  const titleClass =
    titleSize === "page"
      ? pageTitleClass
      : titleSize === "section"
        ? sectionTitleClass
        : cardTitleClass;
  return (
    <div className={cn("flex flex-wrap items-start justify-between gap-4", className)}>
      <div>
        {eyebrow ? <Eyebrow>{eyebrow}</Eyebrow> : null}
        <h1 className={cn(titleClass, eyebrow && "mt-2")}>{title}</h1>
        {description ? <p className={cn("mt-2", bodyTextClass)}>{description}</p> : null}
      </div>
      {action}
    </div>
  );
}

type ButtonVariant = keyof typeof buttonClasses;
type ButtonSize = keyof typeof buttonSizeClasses;

export function Button({
  variant = "primary",
  size = "default",
  className,
  type = "button",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: ButtonVariant;
  size?: ButtonSize;
}) {
  return (
    <button
      type={type}
      className={cn(buttonClasses[variant], buttonSizeClasses[size], focusClass, className)}
      {...props}
    />
  );
}

export function ButtonLink({
  variant = "primary",
  size = "default",
  className,
  ...props
}: AnchorHTMLAttributes<HTMLAnchorElement> & {
  variant?: ButtonVariant;
  size?: ButtonSize;
}) {
  return (
    <a
      className={cn(
        "inline-flex min-h-11 items-center justify-center",
        buttonClasses[variant],
        buttonSizeClasses[size],
        focusClass,
        className,
      )}
      {...props}
    />
  );
}

export function IconButton({
  variant = "plain",
  className,
  type = "button",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: keyof typeof iconButtonClasses;
}) {
  return (
    <button
      type={type}
      className={cn(iconButtonClasses[variant], focusClass, className)}
      {...props}
    />
  );
}

export function TextLink({
  className,
  ...props
}: AnchorHTMLAttributes<HTMLAnchorElement>) {
  return (
    <a
      className={cn(
        "text-sm font-semibold text-accent hover:underline",
        focusClass,
        className,
      )}
      {...props}
    />
  );
}

export function Field({
  label,
  htmlFor,
  labelSize = "default",
  error,
  success,
  hint,
  children,
  className,
}: {
  label: ReactNode;
  htmlFor?: string;
  labelSize?: keyof typeof fieldLabelClasses;
  error?: ReactNode;
  success?: ReactNode;
  hint?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={className}>
      <label htmlFor={htmlFor} className={fieldLabelClasses[labelSize]}>
        {label}
      </label>
      {children}
      {error ? (
        <p role="alert" className={cn("mt-1", feedbackClasses.error)}>
          {error}
        </p>
      ) : success ? (
        <p role="status" className={cn("mt-1", feedbackClasses.success)}>
          {success}
        </p>
      ) : hint ? (
        <p className="mt-1 text-xs text-text-secondary">{hint}</p>
      ) : null}
    </div>
  );
}

type InputVariant = keyof typeof inputClasses;

export function Input({
  variant = "surface",
  className,
  ...props
}: InputHTMLAttributes<HTMLInputElement> & { variant?: InputVariant }) {
  return <input className={cn(inputClasses[variant], focusClass, className)} {...props} />;
}

export function Select({
  variant = "background",
  className,
  ...props
}: SelectHTMLAttributes<HTMLSelectElement> & { variant?: InputVariant }) {
  return <select className={cn(inputClasses[variant], focusClass, className)} {...props} />;
}

export function Textarea({
  variant = "background",
  className,
  ...props
}: TextareaHTMLAttributes<HTMLTextAreaElement> & { variant?: InputVariant }) {
  return (
    <textarea className={cn(inputClasses[variant], focusClass, className)} {...props} />
  );
}

export function Checkbox({
  className,
  type = "checkbox",
  ...props
}: InputHTMLAttributes<HTMLInputElement>) {
  return <input type={type} className={cn(checkboxClass, className)} {...props} />;
}

export function Feedback({
  tone = "error",
  className,
  ...props
}: HTMLAttributes<HTMLParagraphElement> & {
  tone?: keyof typeof feedbackClasses;
}) {
  return (
    <p
      role={tone === "error" ? "alert" : "status"}
      className={cn(feedbackClasses[tone], className)}
      {...props}
    />
  );
}

export function Card({
  variant = "default",
  className,
  ...props
}: HTMLAttributes<HTMLElement> & { variant?: keyof typeof cardClasses }) {
  return <section className={cn(cardClasses[variant], className)} {...props} />;
}

export function FormCard({
  className,
  ...props
}: FormHTMLAttributes<HTMLFormElement>) {
  return <form className={cn(cardClasses.form, className)} {...props} />;
}

export function StatCard({
  label,
  value,
  detail,
  accountPadding = false,
  className,
}: {
  label: ReactNode;
  value: ReactNode;
  detail?: ReactNode;
  accountPadding?: boolean;
  className?: string;
}) {
  return (
    <div className={cn(accountPadding ? cardClasses.accountStat : cardClasses.stat, className)}>
      <p className="text-xs font-semibold uppercase tracking-wider text-text-secondary">
        {label}
      </p>
      <p className="mt-2 font-mono text-2xl font-bold text-text-primary">{value}</p>
      {detail ? <p className="mt-2 text-sm text-text-secondary">{detail}</p> : null}
    </div>
  );
}

export function EmptyState({
  title,
  description,
  action,
  compact = false,
  className,
}: {
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  compact?: boolean;
  className?: string;
}) {
  return (
    <div className={cn(compact ? cardClasses.emptyCompact : cardClasses.empty, className)}>
      <h2 className="font-display text-2xl font-bold text-text-primary">{title}</h2>
      {description ? (
        <p className="mt-2 text-sm text-text-secondary">{description}</p>
      ) : null}
      {action ? <div className="mt-6">{action}</div> : null}
    </div>
  );
}

export function Badge({
  variant = "status",
  className,
  ...props
}: HTMLAttributes<HTMLSpanElement> & { variant?: keyof typeof badgeClasses }) {
  return <span className={cn(badgeClasses[variant], className)} {...props} />;
}

export function TableWrapper({
  className,
  ...props
}: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn(tableClasses.wrapper, className)} {...props} />;
}

export function Table({
  className,
  ...props
}: TableHTMLAttributes<HTMLTableElement>) {
  return <table className={cn(tableClasses.table, className)} {...props} />;
}

export function TableHead({
  className,
  ...props
}: HTMLAttributes<HTMLTableSectionElement>) {
  return <thead className={cn(tableClasses.head, className)} {...props} />;
}

export function TableBody({
  className,
  ...props
}: HTMLAttributes<HTMLTableSectionElement>) {
  return <tbody className={cn(tableClasses.body, className)} {...props} />;
}

export function TableHeaderCell({
  align = "left",
  className,
  ...props
}: ThHTMLAttributes<HTMLTableCellElement> & { align?: "left" | "right" }) {
  return (
    <th
      className={cn(
        align === "right" ? tableClasses.headerCellRight : tableClasses.headerCell,
        className,
      )}
      {...props}
    />
  );
}

export function TableCell({
  align = "left",
  className,
  ...props
}: TdHTMLAttributes<HTMLTableCellElement> & { align?: "left" | "right" }) {
  return (
    <td
      className={cn(align === "right" ? tableClasses.cellRight : tableClasses.cell, className)}
      {...props}
    />
  );
}

export function TableEmptyCell({
  className,
  ...props
}: TdHTMLAttributes<HTMLTableCellElement>) {
  return <td className={cn(tableClasses.emptyCell, className)} {...props} />;
}

export interface NavigationItem {
  label: ReactNode;
  href: string;
  active?: boolean;
  external?: boolean;
}

export function DesktopNavigation({
  items,
  ariaLabel = "Primary navigation",
  onNavigate,
}: {
  items: NavigationItem[];
  ariaLabel?: string;
  onNavigate?: (item: NavigationItem) => void;
}) {
  return (
    <nav aria-label={ariaLabel} className={navigationClasses.desktopNav}>
      {items.map((item) => (
        <a
          key={item.href}
          href={item.href}
          target={item.external ? "_blank" : undefined}
          rel={item.external ? "noopener noreferrer" : undefined}
          data-external={item.external || undefined}
          aria-current={item.active ? "page" : undefined}
          onClick={onNavigate ? (event) => { event.preventDefault(); onNavigate(item); } : undefined}
          className={cn(
            navigationClasses.desktopLink,
            item.active
              ? navigationClasses.desktopLinkActive
              : navigationClasses.desktopLinkInactive,
          )}
        >
          {item.label}
        </a>
      ))}
    </nav>
  );
}

export function MobileNavigation({
  items,
  footer,
  ariaLabel = "Mobile navigation",
  onNavigate,
}: {
  items: NavigationItem[];
  footer?: ReactNode;
  ariaLabel?: string;
  onNavigate?: (item: NavigationItem) => void;
}) {
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);
  const toggleRef = useRef<HTMLButtonElement>(null);
  const drawerRef = useRef<HTMLElement>(null);

  useEffect(() => {
    if (!open) return;
    drawerRef.current
      ?.querySelector<HTMLElement>("a[href], button:not([disabled])")
      ?.focus();
    const closeAndRestoreFocus = () => {
      setOpen(false);
      toggleRef.current?.focus();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        closeAndRestoreFocus();
        return;
      }
      if (event.key !== "Tab" || !containerRef.current) return;
      const focusable = [
        ...containerRef.current.querySelectorAll<HTMLElement>(
          "a[href], button:not([disabled])",
        ),
      ].filter((element) => element.offsetParent !== null);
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
    const onClickOutside = (event: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("keydown", onKeyDown);
    document.addEventListener("mousedown", onClickOutside);
    return () => {
      document.removeEventListener("keydown", onKeyDown);
      document.removeEventListener("mousedown", onClickOutside);
    };
  }, [open]);

  return (
    <div ref={containerRef} className="lg:hidden">
      <button
        ref={toggleRef}
        type="button"
        aria-expanded={open}
        aria-controls="mobile-nav-drawer"
        aria-label={open ? "Close navigation menu" : "Open navigation menu"}
        onClick={() => setOpen((value) => !value)}
        className={cn(iconButtonClasses.bordered, focusClass)}
      >
        {open ? <X className="h-5 w-5" /> : <Menu className="h-5 w-5" />}
      </button>
      {open ? (
        <nav ref={drawerRef} id="mobile-nav-drawer" aria-label={ariaLabel} className={navigationClasses.mobileDrawer}>
          <ul className="space-y-1">
            {items.map((item) => (
              <li key={item.href}>
                <a
                  href={item.href}
                  target={item.external ? "_blank" : undefined}
                  rel={item.external ? "noopener noreferrer" : undefined}
                  data-external={item.external || undefined}
                  aria-current={item.active ? "page" : undefined}
                  onClick={(event) => {
                    setOpen(false);
                    if (onNavigate) {
                      event.preventDefault();
                      onNavigate(item);
                    }
                  }}
                  className={cn(
                    navigationClasses.mobileLink,
                    item.active
                      ? navigationClasses.mobileLinkActive
                      : navigationClasses.mobileLinkInactive,
                  )}
                >
                  {item.label}
                </a>
              </li>
            ))}
            {footer ? <li className="mt-2 border-t border-border pt-2">{footer}</li> : null}
          </ul>
        </nav>
      ) : null}
    </div>
  );
}

export function TopHeader({
  brand,
  navigation,
  actions,
  mobileNavigation,
  className,
}: {
  brand: ReactNode;
  navigation?: ReactNode;
  actions?: ReactNode;
  mobileNavigation?: ReactNode;
  className?: string;
}) {
  return (
    <header className={cn(navigationClasses.header, className)}>
      <div className={navigationClasses.headerInner}>
        <div className="flex items-center gap-8">
          {brand}
          {navigation}
        </div>
        <div className="flex items-center gap-1 sm:gap-2">
          {actions}
          {mobileNavigation}
        </div>
      </div>
    </header>
  );
}

export function SidebarNavigation({
  items,
  variant = "admin",
  eyebrow,
  ariaLabel,
  onNavigate,
}: {
  items: NavigationItem[];
  variant?: "account" | "admin";
  eyebrow?: ReactNode;
  ariaLabel: string;
  onNavigate?: (item: NavigationItem) => void;
}) {
  return (
    <nav
      aria-label={ariaLabel}
      className={
        variant === "admin"
          ? navigationClasses.adminSidebar
          : navigationClasses.accountSidebar
      }
    >
      {eyebrow ? (
        <p className="hidden px-3 py-1 font-mono text-xs font-semibold uppercase tracking-wider text-accent lg:block">
          {eyebrow}
        </p>
      ) : null}
      {items.map((item) => (
        <a
          key={item.href}
          href={item.href}
          target={item.external ? "_blank" : undefined}
          rel={item.external ? "noopener noreferrer" : undefined}
          data-external={item.external || undefined}
          aria-current={item.active ? "page" : undefined}
          onClick={onNavigate ? (event) => { event.preventDefault(); onNavigate(item); } : undefined}
          className={
            variant === "account"
              ? navigationClasses.accountSidebarLink
              : cn(
                  navigationClasses.sidebarLink,
                  item.active
                    ? navigationClasses.sidebarLinkActive
                    : navigationClasses.sidebarLinkInactive,
                )
          }
        >
          {item.label}
        </a>
      ))}
    </nav>
  );
}

export interface FooterColumnData {
  title: ReactNode;
  links: NavigationItem[];
}

export function Footer({
  brand,
  description,
  columns = [],
  bottomLeft,
  bottomRight,
  onNavigate,
}: {
  brand?: ReactNode;
  description?: ReactNode;
  columns?: FooterColumnData[];
  bottomLeft?: ReactNode;
  bottomRight?: ReactNode;
  onNavigate?: (item: NavigationItem) => void;
}) {
  return (
    <footer className={footerClasses.root}>
      <div className={footerClasses.inner}>
        <div className={footerClasses.grid}>
          <div className="lg:col-span-2">
            {brand}
            {description ? (
              <p className="mt-4 max-w-sm text-sm leading-relaxed text-text-secondary">
                {description}
              </p>
            ) : null}
          </div>
          {columns.map((column, index) => (
            <div key={index}>
              <h2 className={footerClasses.columnTitle}>{column.title}</h2>
              <ul className={footerClasses.columnList}>
                {column.links.map((link) => (
                  <li key={link.href + String(link.label)}>
                    <a
                      href={link.href}
                      target={link.external ? "_blank" : undefined}
                      rel={link.external ? "noopener noreferrer" : undefined}
                      onClick={onNavigate && !link.external ? (event) => { event.preventDefault(); onNavigate(link); } : undefined}
                      className={footerClasses.link}
                    >
                      {link.label}
                    </a>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </div>
        {bottomLeft || bottomRight ? (
          <div className={footerClasses.bottom}>
            <p>{bottomLeft}</p>
            <p className="font-mono">{bottomRight}</p>
          </div>
        ) : null}
      </div>
    </footer>
  );
}

export function AuthShell({
  title,
  description,
  children,
  footer,
}: {
  title: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
}) {
  return (
    <div className="mx-auto flex w-full max-w-md flex-col justify-center">
      <h1 className="font-display text-3xl font-bold text-text-primary">{title}</h1>
      {description ? <p className="mt-2 text-sm text-text-secondary">{description}</p> : null}
      {children}
      {footer}
    </div>
  );
}

export function AccountLayout({
  navigation,
  children,
}: {
  navigation: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="mx-auto max-w-7xl px-4 py-10 sm:px-6 lg:px-8">
      <div className="grid grid-cols-1 gap-8 lg:grid-cols-4">
        <aside className="lg:col-span-1">{navigation}</aside>
        <div className="lg:col-span-3">{children}</div>
      </div>
    </div>
  );
}

export function AdminLayout({
  eyebrow,
  identity,
  badge,
  navigation,
  children,
}: {
  eyebrow?: ReactNode;
  identity?: ReactNode;
  badge?: ReactNode;
  navigation: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="mx-auto max-w-7xl px-4 py-8 sm:px-6 lg:px-8">
      {eyebrow || identity || badge ? (
        <div className="mb-6 flex flex-wrap items-center justify-between gap-4 border-b border-border pb-4">
          <div>
            {eyebrow ? <Eyebrow>{eyebrow}</Eyebrow> : null}
            {identity ? <p className="text-xs text-text-secondary">{identity}</p> : null}
          </div>
          {badge}
        </div>
      ) : null}
      <div className="grid grid-cols-1 gap-8 lg:grid-cols-5">
        <aside className="lg:col-span-1">{navigation}</aside>
        <div className="lg:col-span-4">{children}</div>
      </div>
    </div>
  );
}

export function LoadingState({ label = "Loading" }: { label?: string }) {
  return (
    <div className={stateClasses.loadingWrapper}>
      <div className={stateClasses.spinner} aria-label={label} />
    </div>
  );
}

export function ErrorState({
  title = "Something went wrong",
  message,
  action,
}: {
  title?: ReactNode;
  message: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className={stateClasses.stateWrapper}>
      <h2 className="font-display text-2xl font-bold text-text-primary">{title}</h2>
      <p className="mt-2 text-sm text-text-secondary">{message}</p>
      {action ? <div className="mt-6">{action}</div> : null}
    </div>
  );
}

export function NotFoundState({
  title = "Page not found",
  message = "The requested page could not be located.",
  action,
}: {
  title?: ReactNode;
  message?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className={stateClasses.stateWrapper}>
      <p className="font-mono text-sm font-semibold text-accent">404</p>
      <h1 className="mt-2 font-display text-3xl font-bold text-text-primary">{title}</h1>
      <p className="mt-2 text-sm text-text-secondary">{message}</p>
      {action ? <div className="mt-6">{action}</div> : null}
    </div>
  );
}
