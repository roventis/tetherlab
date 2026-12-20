export const colorTokens = {
  light: {
    primary: "#0f172a",
    secondary: "#1e293b",
    accent: "#0d9488",
    background: "#f8fafc",
    surface: "#ffffff",
    surfaceElevated: "#f1f5f9",
    textPrimary: "#0f172a",
    textSecondary: "#475569",
    border: "#e2e8f0",
    success: "#059669",
    warning: "#d97706",
    error: "#dc2626",
    info: "#0284c7",
  },
  dark: {
    primary: "#f8fafc",
    secondary: "#cbd5e1",
    accent: "#14b8a6",
    background: "#090d16",
    surface: "#111827",
    surfaceElevated: "#1e293b",
    textPrimary: "#f8fafc",
    textSecondary: "#94a3b8",
    border: "#1f2937",
    success: "#10b981",
    warning: "#f59e0b",
    error: "#ef4444",
    info: "#38bdf8",
  },
} as const;

export const fontTokens = {
  display: {
    family: "Space Grotesk",
    cssVariable: "--font-space-grotesk",
    weights: [600, 700],
    subset: "latin",
  },
  sans: {
    family: "Plus Jakarta Sans",
    cssVariable: "--font-plus-jakarta-sans",
    weights: [400, 500, 600],
    subset: "latin",
  },
  mono: {
    family: "JetBrains Mono",
    cssVariable: "--font-jetbrains-mono",
    weights: [600],
    subset: "latin",
  },
} as const;

/** Tailwind CSS v4 default breakpoints used by the original classes. */
export const breakpointTokens = {
  sm: "40rem",
  md: "48rem",
  lg: "64rem",
  xl: "80rem",
  "2xl": "96rem",
} as const;

export const layoutTokens = {
  container: "max-w-7xl",
  containerPadding: "px-4 sm:px-6 lg:px-8",
  headerHeight: "h-16",
  authMaxWidth: "max-w-md",
  contentMaxWidth: "max-w-3xl",
  accountGrid: "lg:grid-cols-4",
  adminGrid: "lg:grid-cols-5",
} as const;

export const iconTokens = {
  library: "lucide-react",
  originalVersion: "0.468.0",
  defaultSizeClass: "h-5 w-5",
  compactSizeClass: "h-4 w-4",
  strokeWidth: 2,
} as const;
