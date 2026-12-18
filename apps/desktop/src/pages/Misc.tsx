import { useState } from "react";
import {
  Bell, BookOpen, CheckCheck, ChevronDown, LifeBuoy, Mail, ShieldAlert,
} from "lucide-react";
import {
  Badge, Button, Card, CardHeader, DataTable, EmptyState, ErrorState, Field,
  Input, Pagination, Skeleton, Textarea, useToast,
} from "../components/ui";
import { formatDate, passwordIssues } from "@tetherlab/shared";
import { errorMessage, useApp, useAsync } from "../lib/core";
import { openExternalLink } from "../design-adapter";
import { StatusBadge } from "../components/Shell";

/* ---------------- Notifications ---------------- */

export function NotificationsPage() {
  const { api, refreshTick, refresh } = useApp();
  const toast = useToast();
  const [search, setSearch] = useState("");
  const [page, setPage] = useState(1);
  const { data, error, loading, reload } = useAsync(
    () => api.notifications({ search, page, page_size: 15 }),
    [search, page, refreshTick],
  );
  const unread = data?.items.filter((n) => !n.read).length ?? 0;

  async function markRead(id: string) {
    try {
      await api.markNotificationRead(id);
      refresh();
    } catch (e) {
      toast("error", "Could not mark read", errorMessage(e));
    }
  }

  async function markAll() {
    try {
      await api.markAllNotificationsRead();
      toast("success", "All notifications marked read");
      refresh();
    } catch (e) {
      toast("error", "Could not mark all read", errorMessage(e));
    }
  }

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-3">
        <div>
          <h2 className="font-display text-2xl font-bold text-text-primary">Notifications</h2>
          <p className="text-sm text-text-secondary">
            Account events, results and admin announcements.
          </p>
        </div>
        <Button className="ml-auto" onClick={() => void markAll()} disabled={unread === 0}>
          <CheckCheck size={15} /> Mark all read
        </Button>
      </div>

      <div className="relative max-w-md">
        <Bell size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
        <Input className="pl-9" placeholder="Search notifications…" aria-label="Search notifications" value={search}
          onChange={(e) => { setSearch(e.target.value); setPage(1); }} />
      </div>

      <Card>
        {loading && !data ? (
          <div className="space-y-2 px-5 py-4">{[0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-12" />)}</div>
        ) : error ? (
          <ErrorState message={error} onRetry={reload} />
        ) : data && data.items.length === 0 ? (
          <EmptyState title="No notifications" body="Results and announcements will appear here." />
        ) : (
          <>
            <ul className="divide-y divide-border">
              {data?.items.map((n) => (
                <li key={n.id} className={`flex gap-3 px-5 py-4 ${n.read ? "opacity-70" : ""}`}>
                  <span className={`mt-1.5 h-2 w-2 shrink-0 rounded-full ${n.read ? "bg-border" : "bg-accent"}`} />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <p className="text-sm font-semibold text-text-primary">{n.title}</p>
                      <Badge tone={n.kind === "success" ? "accent" : n.kind === "warning" ? "warning" : n.kind === "announcement" ? "violet" : "neutral"}>
                        {n.kind}
                      </Badge>
                    </div>
                    <p className="mt-0.5 text-sm leading-relaxed text-text-secondary">{n.body}</p>
                    <p className="mt-1 text-xs text-text-secondary">{formatDate(n.created_at)}</p>
                  </div>
                  {!n.read && (
                    <Button variant="ghost" className="h-fit px-2.5 py-1 text-xs" onClick={() => void markRead(n.id)}>
                      Mark read
                    </Button>
                  )}
                </li>
              ))}
            </ul>
            {data && <Pagination page={data.page} pageSize={data.page_size} total={data.total} onPage={setPage} />}
          </>
        )}
      </Card>
    </div>
  );
}

/* ---------------- Documentation ---------------- */

const DOC_SECTIONS: { title: string; body: string[] }[] = [
  {
    title: "What TETHERLAB is (and is not)",
    body: [
      "TETHERLAB is an educational tool for learning how USDT-style transfers work on TRC20 (TRON), ERC20 (Ethereum) and BEP20 (BNB Smart Chain). It is not affiliated with Tether, does not issue or redeem USDT, and never custodies funds.",
      "USDT and credits are fictional values with no cash value. They cannot be withdrawn, transferred to a wallet, or exchanged for real assets.",
    ],
  },
  {
    title: "Local Mode",
    body: [
      "Local runs happen entirely on the TETHERLAB server. Starting a package debits fictional credits atomically and produces an educational step log explaining the fee and confirmation model of that network.",
      "A reference (TL-…) is an internal ID. It is not a blockchain transaction hash, and no block confirmation exists for it. Any product claiming otherwise is misleading you.",
    ],
  },
  {
    title: "Testnet mode",
    body: [
      "Testnets are public test blockchains with valueless test assets. TETHERLAB shows verified configuration for TRON Shasta, Ethereum Sepolia and BSC testnet, with links to official explorers and faucets.",
      "There is no official Tether USDT contract on Sepolia or BSC testnet — tokens labelled USDT there are third-party mocks. TRON provides a test token on Shasta; it is not Tether-issued. Transaction broadcast is unavailable in this build, and TETHERLAB will never ask for your seed phrase or private key.",
    ],
  },
  {
    title: "Credits",
    body: [
      "Credits gate packages so you can practise budgeting runs. You receive a welcome grant, can request more (admin-reviewed), and every movement is recorded in an immutable server-side ledger.",
      "Credits are separate from subscription payments: paying for Pro never buys credits or tokens, and credits can never be bought with real money inside the app.",
    ],
  },
  {
    title: "Crypto subscription payments",
    body: [
      "Cryptocurrency is the only external payment method, and it buys software access only. An invoice is created per plan and network, expires after 30 minutes, and access is granted only after independent verification — a signed provider webhook matched against the invoice amount, currency and reference.",
      "Manual admin review can reject or mark an invoice refunded; it can never grant access. In the local development build no payment processor is connected, invoices are clearly labelled as test-double records, and no real receiving address exists.",
    ],
  },
  {
    title: "Safety rules",
    body: [
      "Never enter a seed phrase or private key into any app, support chat or website claiming to 'verify' your wallet. Legitimate software never needs them.",
      "Check the network before any real transfer: sending ERC20 USDT to a TRC20 address (or the reverse) on mainnet can permanently lose funds. Practising that distinction is exactly what this is for.",
    ],
  },
  {
    title: "Keyboard shortcuts",
    body: [
      "Ctrl+K opens page search. Ctrl+1 Overview, Ctrl+2 USDT, Ctrl+3 Transactions, Ctrl+, Settings. Esc closes dialogs and panels.",
    ],
  },
];

export function DocsPage() {
  const [open, setOpen] = useState(0);
  const [search, setSearch] = useState("");
  const sections = DOC_SECTIONS.filter(
    (s) =>
      s.title.toLowerCase().includes(search.toLowerCase()) ||
      s.body.some((b) => b.toLowerCase().includes(search.toLowerCase())),
  );
  return (
    <div className="space-y-5">
      <div>
        <h2 className="font-display text-2xl font-bold text-text-primary">Documentation</h2>
        <p className="text-sm text-text-secondary">
          How Local Mode, testnet mode, credits and payments work.
        </p>
      </div>
      <div className="relative max-w-md">
        <BookOpen size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
        <Input className="pl-9" placeholder="Search documentation…" aria-label="Search documentation" value={search}
          onChange={(e) => setSearch(e.target.value)} />
      </div>
      <div className="space-y-3">
        {sections.map((section, i) => (
          <Card key={section.title}>
            <button
              className="focus-visible:outline-2 focus-visible:outline-accent flex w-full items-center justify-between px-5 py-4 text-left"
              onClick={() => setOpen(open === i ? -1 : i)}
              aria-expanded={open === i}
            >
              <span className="font-display text-lg font-semibold text-text-primary">{section.title}</span>
              <ChevronDown
                size={17}
                className={`text-text-secondary transition-transform ${open === i ? "rotate-180" : ""}`}
              />
            </button>
            {open === i && (
              <div className="space-y-3 border-t border-border px-5 py-4">
                {section.body.map((paragraph, j) => (
                  <p key={j} className="max-w-3xl text-sm leading-relaxed text-text-secondary">
                    {paragraph}
                  </p>
                ))}
              </div>
            )}
          </Card>
        ))}
        {sections.length === 0 && (
          <Card><EmptyState title="No matching topics" body="Try a different search term." /></Card>
        )}
      </div>
    </div>
  );
}

/* ---------------- Settings ---------------- */

export function SettingsPage() {
  const { api, user, setUser, config, logoutAll, endSession } = useApp();
  const toast = useToast();
  const [fullName, setFullName] = useState(user?.full_name ?? "");
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [savingProfile, setSavingProfile] = useState(false);
  const [savingPassword, setSavingPassword] = useState(false);
  const firebaseMode = config?.auth_mode === "firebase";

  async function saveProfile() {
    setSavingProfile(true);
    try {
      const { user: updated } = await api.updateMe(fullName.trim());
      setUser(updated);
      toast("success", "Profile updated");
    } catch (e) {
      toast("error", "Update failed", errorMessage(e));
    } finally {
      setSavingProfile(false);
    }
  }

  async function savePassword() {
    const issues = passwordIssues(newPassword);
    if (issues.length) {
      toast("error", "Weak password", `Password needs ${issues.join(", ")}.`);
      return;
    }
    setSavingPassword(true);
    try {
      await api.changePassword(currentPassword, newPassword);
      setCurrentPassword("");
      setNewPassword("");
      // The server revokes every session on password change, so return to
      // the sign-in screen instead of leaving a dead authenticated page.
      toast("success", "Password changed - sign in again");
      await endSession("Password changed - sign in again with your new password.");
    } catch (e) {
      toast("error", "Password change failed", errorMessage(e));
    } finally {
      setSavingPassword(false);
    }
  }

  return (
    <div className="space-y-5">
      <div>
        <h2 className="font-display text-2xl font-bold text-text-primary">Settings</h2>
        <p className="text-sm text-text-secondary">Profile and security. Appearance follows your operating-system light/dark preference.</p>
      </div>

      <div className="grid gap-5 xl:grid-cols-2">
        <Card>
          <CardHeader title="Profile" subtitle="Stored on the TETHERLAB server" />
          <div className="space-y-4 px-5 py-4">
            <Field label="Full name">
              <Input type="text" autoComplete="name" aria-label="Full name" value={fullName} onChange={(e) => setFullName(e.target.value)} />
            </Field>
            <Field label="Email" hint="Email changes require re-verification and are not available in this build.">
              <Input type="email" autoComplete="email" aria-label="Email" value={user?.email ?? ""} disabled />
            </Field>
            <div className="flex flex-wrap gap-2">
              <StatusBadge status={user?.status ?? "active"} />
              <Badge tone={user?.email_verified ? "accent" : "warning"}>
                {user?.email_verified ? "Email verified" : "Email not verified"}
              </Badge>
              <Badge tone="neutral">{firebaseMode ? "Firebase Auth" : "Local dev auth"}</Badge>
              <Badge tone={user?.subscription_tier === "pro" ? "accent" : "neutral"}>
                {user?.subscription_tier === "pro" ? "Pro" : "Free"} plan
              </Badge>
            </div>
            {user?.subscription_expires_at && (
              <p className="text-sm text-text-secondary">
                Pro access until {formatDate(user.subscription_expires_at)}
              </p>
            )}
            <Button variant="primary" loading={savingProfile} onClick={() => void saveProfile()}>
              Save profile
            </Button>
          </div>
        </Card>

        <div className="space-y-5">
          <Card>
            <CardHeader title="Security" subtitle="Password management" />
            <div className="space-y-4 px-5 py-4">
              {firebaseMode ? (
                <p className="text-sm leading-relaxed text-text-secondary">
                  Passwords are managed by Firebase Authentication. Use
                  “Forgot password” on the sign-in screen to reset yours; the
                  TETHERLAB server never sees or stores it.
                </p>
              ) : (
                <>
                  <Field label="Current password">
                    <Input type="password" autoComplete="current-password" aria-label="Current password"
                      value={currentPassword} onChange={(e) => setCurrentPassword(e.target.value)} />
                  </Field>
                  <Field label="New password" hint="At least 10 characters with upper, lower and a number.">
                    <Input type="password" autoComplete="new-password" aria-label="New password"
                      value={newPassword} onChange={(e) => setNewPassword(e.target.value)} />
                  </Field>
                  <Button variant="primary" loading={savingPassword} onClick={() => void savePassword()}>
                    Change password
                  </Button>
                </>
              )}
            </div>
          </Card>

          <Card>
            <CardHeader title="Sessions" subtitle="Sign out on every device" />
            <div className="space-y-3 px-5 py-4">
              <p className="text-sm leading-relaxed text-text-secondary">
                Revokes every refresh session for your account, including this
                one. You will need to sign in again everywhere.
              </p>
              <Button variant="outline" onClick={() => void logoutAll()}>
                Sign out everywhere
              </Button>
            </div>
          </Card>

          <Card>
            <CardHeader title="Appearance" subtitle="Operating-system preference" />
            <div className="px-5 py-4">
              <p className="text-sm leading-relaxed text-text-secondary">
                TetherLab uses a light-first design and automatically
                follows your operating system dark-mode preference. There is no
                manual theme switch in this design.
              </p>
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

/* ---------------- Support ---------------- */

export function SupportPage() {
  const { api, config, refreshTick } = useApp();
  const toast = useToast();
  const [subject, setSubject] = useState("");
  const [message, setMessage] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const announcements = useAsync(() => api.announcements(), [refreshTick]);

  function compose() {
    if (!subject.trim()) {
      setFormError("Enter a subject before composing your email.");
      return;
    }
    if (!message.trim()) {
      setFormError("Enter a message before composing your email.");
      return;
    }
    if (subject.trim().length < 4 || message.trim().length < 10) {
      setFormError("Give a subject of at least 4 characters and a message of at least 10 characters.");
      return;
    }
    setFormError(null);
    const body = encodeURIComponent(
      `${message}\n\n---\nTETHERLAB ${config?.settings.version ?? ""} · educational (fictional values)`,
    );
    const result = openExternalLink(
      `mailto:support@tetherlab.local?subject=${encodeURIComponent(subject)}&body=${body}`,
    );
    toast(
      result.opened ? "info" : "warning",
      result.opened ? "Opening your mail client" : "Mail client unavailable",
      result.opened
        ? "No support backend is connected in this local build; the message opens in your own mail app."
        : "External links are blocked in the Tauri build until an opener permission is separately approved.",
    );
  }

  return (
    <div className="space-y-5">
      <div>
        <h2 className="font-display text-2xl font-bold text-text-primary">Help and Support</h2>
        <p className="text-sm text-text-secondary">
          Answers first, then a direct line if you still need help.
        </p>
      </div>

      <div className="rounded-lg border border-border bg-surface-elevated px-4 py-3 text-sm leading-relaxed text-error">
        <p className="flex items-start gap-2">
          <ShieldAlert size={16} className="mt-0.5 shrink-0" />
          <span>
            Support will <strong>never</strong> ask for your seed phrase, private
            key or password. Anyone who does is trying to steal from you —
            close the conversation.
          </span>
        </p>
      </div>

      <div className="grid gap-5 xl:grid-cols-2">
        <Card>
          <CardHeader title="Contact support" subtitle="Opens your mail client (local build)" />
          <div className="space-y-4 px-5 py-4">
            <Field label="Subject">
              <Input type="text" aria-label="Support subject" placeholder="What do you need help with?" value={subject}
                onChange={(e) => { setSubject(e.target.value); setFormError(null); }} />
            </Field>
            <Field label="Message">
              <Textarea aria-label="Support message" placeholder="Describe the issue. Never include passwords, seed phrases or private keys."
                value={message} onChange={(e) => { setMessage(e.target.value); setFormError(null); }} />
            </Field>
            {formError && (
              <p role="alert" className="rounded-lg border border-border bg-surface-elevated px-3.5 py-2.5 text-sm text-error">
                {formError}
              </p>
            )}
            <Button variant="primary" onClick={compose}>
              <Mail size={15} /> Compose email
            </Button>
          </div>
        </Card>

        <Card>
          <CardHeader title="Latest announcements" subtitle="Service notices from the admin" />
          <div className="space-y-4 px-5 py-4">
            {(announcements.data?.items ?? []).map((a) => (
              <article key={a.id} className="border-b border-border pb-4 last:border-0 last:pb-0">
                <p className="flex items-center gap-2 text-sm font-semibold text-text-primary">
                  <LifeBuoy size={14} className="text-accent" /> {a.title}
                </p>
                <p className="mt-1 text-sm leading-relaxed text-text-secondary">{a.body}</p>
                <p className="mt-1 text-xs text-text-secondary">{formatDate(a.created_at)}</p>
              </article>
            ))}
            {announcements.data && announcements.data.items.length === 0 && (
              <p className="text-sm text-text-secondary">No announcements right now.</p>
            )}
          </div>
        </Card>
      </div>
    </div>
  );
}
