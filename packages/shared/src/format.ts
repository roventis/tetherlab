export function formatNumber(n: number): string {
  return new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 }).format(n);
}

/** amounts are always rendered with the fictional-value qualifier. */
export function formatSimulatedUsdt(n: number): string {
  return `${formatNumber(n)} USDT`;
}

export function formatDemoCredits(n: number): string {
  return `${formatNumber(n)} credits`;
}

export function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString("en-GB", {
    day: "2-digit", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit",
  });
}

export function formatDateOnly(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString("en-GB", { day: "2-digit", month: "short", year: "numeric" });
}

export function isValidEmail(email: string): boolean {
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim());
}

/** Password policy shared by client validation and documented for the API. */
export function passwordIssues(password: string): string[] {
  const issues: string[] = [];
  if (password.length < 10) issues.push("at least 10 characters");
  if (!/[a-z]/.test(password)) issues.push("a lowercase letter");
  if (!/[A-Z]/.test(password)) issues.push("an uppercase letter");
  if (!/[0-9]/.test(password)) issues.push("a number");
  return issues;
}

export const NETWORK_LABELS: Record<string, string> = {
  trc20: "TRC20 · TRON",
  erc20: "ERC20 · Ethereum",
  bep20: "BEP20 · BNB Chain",
};

/** Avatar initials: first letter of up to two name parts, letters only. */
export function avatarInitials(fullName: string): string {
  return fullName
    .split(/\s+/)
    .map((part) => (/^\p{L}/u.test(part) ? part[0]! : ""))
    .filter(Boolean)
    .slice(0, 2)
    .join("")
    .toUpperCase();
}

const LEDGER_ENTRY_LABELS: Record<string, string> = {
  welcome_grant: "Welcome grant",
  simulation_spend: "Run spend",
  admin_grant: "Admin grant",
  admin_deduct: "Admin deduction",
  credit_request_approved: "Request approved",
  refund_simulation: "Run refund",
};

/** Friendly display label for a wallet ledger entry type. */
export function ledgerEntryLabel(entryType: string): string {
  return LEDGER_ENTRY_LABELS[entryType] ?? entryType.replaceAll("_", " ");
}

const AUDIT_TARGET_LABELS: Record<string, string> = {
  demo_wallet: "wallet",
  simulation: "local run",
  simulation_run: "local run",
};

/** Friendly display label for an admin audit-log target type. */
export function auditTargetLabel(targetType: string): string {
  return AUDIT_TARGET_LABELS[targetType] ?? targetType.replaceAll("_", " ");
}

const VERIFICATION_LABELS: Record<string, string> = {
  unverified: "Unverified",
  webhook_verified: "Webhook verified",
  provider_requeried: "Provider re-verified",
};

/** Clean display label for an invoice verification state. */
export function verificationLabel(verification: string): string {
  return VERIFICATION_LABELS[verification] ?? verification.replaceAll("_", " ");
}

/** "1 run" / "2 runs" style pluralisation. */
export function pluralize(count: number, singular: string, plural = `${singular}s`): string {
  return `${formatNumber(count)} ${count === 1 ? singular : plural}`;
}
