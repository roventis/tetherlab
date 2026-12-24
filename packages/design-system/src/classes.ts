export const focusClass =
  "focus-visible:outline-2 focus-visible:outline-accent";

export const containerClass = "mx-auto max-w-7xl px-4 sm:px-6 lg:px-8";

export const eyebrowClass =
  "font-mono text-xs font-semibold uppercase tracking-wider text-accent";

export const pageTitleClass =
  "font-display text-3xl font-bold text-text-primary sm:text-4xl";

export const sectionTitleClass =
  "font-display text-2xl font-bold text-text-primary";

export const cardTitleClass =
  "font-display text-lg font-semibold text-text-primary";

export const bodyTextClass = "text-sm text-text-secondary";

export const buttonClasses = {
  primary:
    "rounded-md bg-accent text-sm font-semibold text-white hover:opacity-90 disabled:opacity-50",
  secondary:
    "rounded-md border border-border bg-background text-sm font-semibold text-text-primary hover:bg-surface-elevated disabled:opacity-50",
  secondarySurface:
    "rounded-md border border-border bg-surface text-sm font-semibold text-text-primary hover:bg-surface-elevated disabled:opacity-50",
  ghost:
    "rounded-md text-sm font-semibold text-text-secondary hover:text-text-primary disabled:opacity-50",
  success:
    "rounded-md bg-success text-sm font-semibold text-white hover:opacity-90 disabled:opacity-50",
  error:
    "rounded-md bg-error text-sm font-semibold text-white hover:opacity-90 disabled:opacity-50",
} as const;

export const buttonSizeClasses = {
  compact: "px-3 py-1.5 text-xs",
  small: "min-h-10 px-4 py-2",
  default: "px-4 py-2",
  medium: "px-5 py-2.5",
  large: "min-h-11 px-6 py-3",
  auth: "w-full px-4 py-2.5",
} as const;

export const iconButtonClasses = {
  plain:
    "flex h-11 w-11 items-center justify-center rounded-md text-text-secondary hover:bg-surface-elevated hover:text-text-primary",
  bordered:
    "flex h-11 w-11 items-center justify-center rounded-md border border-border text-text-primary hover:bg-surface-elevated",
  compact:
    "shrink-0 rounded p-1.5 text-text-secondary hover:text-accent",
} as const;

export const fieldLabelClasses = {
  default: "block text-sm font-medium text-text-primary",
  compact: "block text-xs font-medium text-text-primary",
} as const;

export const inputClasses = {
  surface:
    "mt-1 w-full rounded-md border border-border bg-surface px-3 py-2 text-sm text-text-primary",
  background:
    "mt-1 w-full rounded-md border border-border bg-background px-3 py-2 text-sm text-text-primary",
  backgroundMono:
    "mt-1 w-full rounded-md border border-border bg-background px-3 py-2 font-mono text-sm text-text-primary",
  surfaceMono:
    "mt-1 w-full rounded-md border border-border bg-surface px-3 py-2 font-mono text-sm text-text-primary",
  inline:
    "rounded-md border border-border bg-background px-3 py-2 text-sm",
  inlineMono:
    "rounded-md border border-border bg-background px-3 py-2 font-mono text-sm",
  toolbar:
    "min-h-10 rounded-md border border-border bg-surface px-3 py-2 text-sm text-text-primary",
} as const;

export const checkboxClass = "h-4 w-4 accent-accent";

export const cardClasses = {
  default: "rounded-lg border border-border bg-surface",
  padded: "rounded-lg border border-border bg-surface p-6",
  compact: "rounded-lg border border-border bg-surface p-4",
  stat: "rounded-lg border border-border bg-surface p-4",
  accountStat: "rounded-lg border border-border bg-surface p-5",
  form: "space-y-4 rounded-lg border border-border bg-surface p-6",
  empty: "rounded-xl border border-border bg-surface p-12 text-center",
  emptyCompact: "rounded-xl border border-border bg-surface p-8 text-center",
  hover: "rounded-lg border border-border bg-surface transition-colors hover:border-accent",
} as const;

export const tableClasses = {
  wrapper: "overflow-x-auto rounded-lg border border-border bg-surface",
  table: "w-full text-left text-sm",
  head: "border-b border-border text-xs uppercase text-text-secondary",
  body: "divide-y divide-border",
  headerCell: "px-4 py-3",
  headerCellRight: "px-4 py-3 text-right",
  cell: "px-4 py-3",
  cellRight: "px-4 py-3 text-right",
  emptyCell: "px-4 py-8 text-center text-text-secondary",
} as const;

export const badgeClasses = {
  status:
    "rounded-md border border-border bg-surface px-3 py-1 font-mono text-xs font-semibold text-text-primary",
  warning:
    "rounded-md border border-border bg-surface px-2.5 py-1 font-mono text-xs text-warning",
  count:
    "rounded-full bg-accent px-2.5 py-0.5 font-mono text-xs font-semibold text-white",
  cartCount:
    "absolute right-1.5 top-1.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-accent px-1 font-mono text-[10px] font-semibold text-white",
} as const;

export const feedbackClasses = {
  error: "text-sm text-error",
  success: "text-sm text-success",
  warning: "text-sm text-warning",
  info: "text-sm text-info",
} as const;

export const navigationClasses = {
  header:
    "sticky top-0 z-40 border-b border-border bg-surface/95 backdrop-blur",
  headerInner:
    "mx-auto flex h-16 max-w-7xl items-center justify-between gap-4 px-4 sm:px-6 lg:px-8",
  desktopNav: "hidden items-center gap-6 lg:flex",
  desktopLink:
    "text-sm font-semibold transition-colors focus-visible:outline-2 focus-visible:outline-accent",
  desktopLinkActive: "text-accent",
  desktopLinkInactive: "text-text-secondary hover:text-text-primary",
  mobileDrawer:
    "absolute left-0 right-0 top-16 z-50 border-b border-border bg-surface px-4 py-4 shadow-lg",
  mobileLink:
    "flex min-h-11 items-center rounded-md px-3 text-sm font-semibold",
  mobileLinkActive: "bg-surface-elevated text-accent",
  mobileLinkInactive:
    "text-text-secondary hover:bg-surface-elevated hover:text-text-primary",
  accountSidebar:
    "flex flex-wrap gap-2 rounded-lg border border-border bg-surface p-3 lg:flex-col",
  adminSidebar:
    "flex flex-wrap gap-1.5 rounded-lg border border-border bg-surface p-3 lg:flex-col",
  sidebarLink:
    "rounded-md px-3 py-2 text-sm font-semibold transition-colors focus-visible:outline-2 focus-visible:outline-accent",
  sidebarLinkActive: "bg-accent text-white",
  sidebarLinkInactive:
    "text-text-secondary hover:bg-surface-elevated hover:text-text-primary",
  accountSidebarLink:
    "rounded-md px-3 py-2 text-sm font-semibold text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:outline-2 focus-visible:outline-accent",
} as const;

export const footerClasses = {
  root: "border-t border-border bg-surface text-text-secondary",
  inner: "mx-auto max-w-7xl px-4 py-12 sm:px-6 lg:px-8",
  grid: "grid grid-cols-1 gap-8 sm:grid-cols-2 lg:grid-cols-5",
  columnTitle:
    "font-display text-sm font-semibold uppercase tracking-wider text-text-primary",
  columnList: "mt-4 space-y-2.5",
  link:
    "text-sm text-text-secondary transition-colors hover:text-accent focus-visible:outline-2 focus-visible:outline-accent",
  bottom:
    "mt-10 flex flex-col items-start justify-between gap-4 border-t border-border pt-8 text-xs text-text-secondary sm:flex-row sm:items-center",
} as const;

export const stateClasses = {
  loadingWrapper:
    "mx-auto flex min-h-[50vh] max-w-7xl items-center justify-center px-4",
  spinner:
    "h-8 w-8 animate-spin rounded-full border-2 border-border border-t-accent",
  stateWrapper:
    "mx-auto flex min-h-[50vh] max-w-7xl flex-col items-start justify-center px-4 py-16",
} as const;
