import { useEffect, useMemo, useRef, useState } from "react";
import { Check, CheckCheck, ExternalLink, Inbox, Search, Send } from "lucide-react";
import { formatDate } from "@tetherlab/shared";
import {
  Badge, Button, Card, EmptyState, ErrorState, Input, Skeleton, Textarea, Toggle, useToast,
} from "../components/ui";
import { errorMessage, useAdmin, useAsync } from "../lib/core";
import {
  asBool, deviceText, extraApi,
  type ChatMessageRow, type MessageThreadRow,
} from "../lib/extraApi";
import { PageTitle, dash } from "./Admin";

function initials(name?: string | null, email?: string | null): string {
  const src = (name || email || "?").trim();
  return src.split(/\s+/).slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "").join("") || "?";
}

function geoText(t: Partial<MessageThreadRow>): string {
  const parts = [t.geo_city, t.geo_region, t.geo_country].filter(Boolean);
  return parts.length ? `${parts.join(", ")} (approx.)` : "—";
}

export function AdminMessages({ navigate }: { navigate: (r: string) => void }) {
  const { api, refreshTick } = useAdmin();
  const toast = useToast();
  const [search, setSearch] = useState("");
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [reply, setReply] = useState("");
  const [sending, setSending] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);

  const threads = useAsync(() => extraApi.threads(api), [refreshTick]);
  const detail = useAsync(
    () => (selectedId ? extraApi.thread(api, selectedId) : Promise.resolve(null)),
    [selectedId, refreshTick],
  );

  const rows = useMemo(() => [...(threads.data ?? [])]
    .sort((a, b) => (b.last_at ?? "").localeCompare(a.last_at ?? "")), [threads.data]);
  const totalUnread = rows.reduce((n, t) => n + (t.unread ?? 0), 0);
  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return rows.filter((t) =>
      (!unreadOnly || (t.unread ?? 0) > 0) &&
      (!q || [t.user_name, t.user_email, t.last_body, t.geo_city, t.geo_country]
        .filter(Boolean).join(" ").toLowerCase().includes(q)));
  }, [rows, search, unreadOnly]);

  const selected: MessageThreadRow | null =
    rows.find((t) => t.user_id === selectedId) ?? null;
  const detailUser = (detail.data?.user ?? {}) as Record<string, unknown>;
  const info: Partial<MessageThreadRow> = {
    user_name: (detailUser.full_name as string) ?? selected?.user_name,
    user_email: (detailUser.email as string) ?? selected?.user_email,
    registration_ip: (detailUser.registration_ip as string) ?? selected?.registration_ip,
    last_seen_ip: (detailUser.last_seen_ip as string) ?? (detailUser.last_login_ip as string) ?? selected?.last_seen_ip,
    geo_country: (detailUser.geo_country as string) ?? selected?.geo_country,
    geo_region: (detailUser.geo_region as string) ?? selected?.geo_region,
    geo_city: (detailUser.geo_city as string) ?? selected?.geo_city,
    last_device: detailUser.last_device ?? selected?.last_device,
  };
  const messages: ChatMessageRow[] = detail.data?.messages ?? [];

  // Auto-select the newest thread once loaded (desktop inbox behaviour).
  useEffect(() => {
    if (!selectedId && rows.length > 0) setSelectedId(rows[0]!.user_id);
  }, [rows, selectedId]);

  // Mark read on open, then refresh the thread list so badges clear.
  const markedRef = useRef<string | null>(null);
  useEffect(() => {
    if (!selectedId || markedRef.current === selectedId) return;
    markedRef.current = selectedId;
    extraApi.markThreadRead(api, selectedId)
      .then(() => threads.reload())
      .catch(() => { /* unread badge stays; next open retries */ markedRef.current = null; });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedId]);

  useEffect(() => {
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages.length, selectedId]);

  async function send() {
    const body = reply.trim();
    if (!body || !selectedId || sending) return;
    setSending(true);
    try {
      await extraApi.sendMessage(api, selectedId, body);
      setReply("");
      detail.reload(); threads.reload();
    } catch (e) { toast("error", "Reply failed", errorMessage(e)); }
    finally { setSending(false); }
  }

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="shrink-0">
        <PageTitle
          title="Messages"
          sub="Support inbox from the software. Reply here — the user sees it in the app. Geo is approximate (from IP)."
          action={totalUnread > 0
            ? <Badge tone="warning"><Inbox size={12} /> {totalUnread} unread</Badge>
            : <Badge tone="accent"><Check size={12} /> All read</Badge>}
        />
      </div>

      <div className="grid min-h-0 flex-1 gap-3 lg:grid-cols-[320px_minmax(0,1fr)_280px]">
        {/* ---- Thread list ---- */}
        <Card className="flex min-h-0 flex-col overflow-hidden">
          <div className="shrink-0 space-y-2 border-b border-border px-3 py-3">
            <div className="relative">
              <Search size={15} className="absolute top-1/2 left-3 -translate-y-1/2 text-text-secondary" />
              <Input className="mt-0 pl-9" type="search" aria-label="Search conversations"
                placeholder="Search name, email, message…" value={search}
                onChange={(e) => setSearch(e.target.value)} />
            </div>
            <label className="flex items-center justify-between text-xs font-medium text-text-secondary">
              Unread only
              <Toggle label="Unread only" checked={unreadOnly} onChange={setUnreadOnly} />
            </label>
          </div>
          <div className="admin-scroll min-h-0 flex-1" role="listbox" aria-label="Conversations">
            {threads.loading && !threads.data ? (
              <div className="space-y-2 px-3 py-3">{[0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-14" />)}</div>
            ) : threads.error ? (
              <ErrorState message={threads.error} onRetry={threads.reload} />
            ) : filtered.length === 0 ? (
              <EmptyState title="No conversations" body={unreadOnly ? "Nothing unread." : "User messages will appear here."} />
            ) : filtered.map((t) => {
              const unread = t.unread ?? 0;
              const isActive = t.user_id === selectedId;
              return (
                <button key={t.user_id} type="button" role="option" aria-selected={isActive}
                  onClick={() => setSelectedId(t.user_id)}
                  className={`flex w-full items-start gap-3 border-b border-border px-3 py-3 text-left transition-colors hover:bg-surface-elevated ${isActive ? "bg-surface-elevated shadow-[inset_3px_0_0_var(--accent,#14b8a6)]" : ""}`}>
                  <span aria-hidden className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-accent font-mono text-xs font-bold text-white">
                    {initials(t.user_name, t.user_email)}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="flex items-baseline justify-between gap-2">
                      <span className={`truncate text-sm ${unread ? "font-bold" : "font-medium"}`}>{dash(t.user_name ?? t.user_email)}</span>
                      <span className="shrink-0 text-[11px] text-text-secondary">{t.last_at ? formatDate(t.last_at) : ""}</span>
                    </span>
                    <span className="block truncate text-xs text-text-secondary">{dash(t.user_email)}</span>
                    <span className={`mt-0.5 block truncate text-xs ${unread ? "font-semibold text-text-primary" : "text-text-secondary"}`}>
                      {dash(t.last_body)}
                    </span>
                  </span>
                  {unread > 0 && (
                    <span aria-label={`${unread} unread`} className="flex h-5 min-w-5 shrink-0 items-center justify-center rounded-full bg-accent px-1 font-mono text-[11px] font-bold text-white">
                      {unread}
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        </Card>

        {/* ---- Thread view ---- */}
        <Card className="flex min-h-0 flex-col overflow-hidden">
          {!selectedId ? (
            <EmptyState title="Select a conversation" body="Pick a thread on the left to read and reply." />
          ) : (
            <>
              <header className="flex shrink-0 flex-wrap items-center gap-3 border-b border-border px-4 py-3">
                <span aria-hidden className="flex h-9 w-9 items-center justify-center rounded-full bg-accent font-mono text-xs font-bold text-white">
                  {initials(info.user_name, info.user_email)}
                </span>
                <span className="min-w-0">
                  <span className="block truncate text-sm font-semibold">{dash(info.user_name)}</span>
                  <span className="block truncate text-xs text-text-secondary">{dash(info.user_email)}</span>
                </span>
                <Button variant="outline" className="ml-auto px-2.5 py-1 text-xs"
                  onClick={() => navigate(`users?user=${encodeURIComponent(selectedId)}`)}>
                  <ExternalLink size={12} /> User detail
                </Button>
              </header>

              <div ref={scrollRef} className="admin-scroll min-h-0 flex-1 space-y-3 px-4 py-4" aria-live="polite">
                {detail.loading && !detail.data ? (
                  <div className="space-y-2">{[0, 1, 2].map((i) => <Skeleton key={i} className="h-12" />)}</div>
                ) : detail.error ? (
                  <ErrorState message={detail.error} onRetry={detail.reload} />
                ) : messages.length === 0 ? (
                  <EmptyState title="No messages yet" body="Send the first reply below." />
                ) : messages.map((m) => {
                  const fromAdmin = m.sender === "admin" || m.sender === "support";
                  return (
                    <div key={m.id} className={`flex ${fromAdmin ? "justify-end" : "justify-start"}`}>
                      <div className={`max-w-[78%] rounded-2xl px-3.5 py-2.5 text-sm leading-relaxed shadow-sm ${
                        fromAdmin
                          ? "rounded-br-md bg-accent text-white"
                          : "rounded-bl-md bg-surface-elevated text-text-primary"}`}>
                        <p className="whitespace-pre-wrap break-words">{m.body}</p>
                        <p className={`mt-1 flex items-center justify-end gap-1 text-[11px] ${fromAdmin ? "text-white/80" : "text-text-secondary"}`}>
                          {fromAdmin ? "You · " : ""}{formatDate(m.created_at)}
                          {fromAdmin && (asBool(m.read_by_user)
                            ? <span className="inline-flex items-center gap-0.5"><CheckCheck size={12} /> Read</span>
                            : <span className="inline-flex items-center gap-0.5"><Check size={12} /> Sent</span>)}
                        </p>
                      </div>
                    </div>
                  );
                })}
              </div>

              <div className="shrink-0 border-t border-border px-4 py-3">
                <label className="sr-only" htmlFor="admin-reply">Reply to user</label>
                <div className="flex items-end gap-2">
                  <Textarea id="admin-reply" rows={2} className="min-h-11 flex-1 resize-none"
                    placeholder={`Reply to ${dash(info.user_name)}… (Enter to send)`}
                    value={reply} onChange={(e) => setReply(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); void send(); }
                    }} />
                  <Button variant="primary" loading={sending} disabled={!reply.trim()} onClick={() => void send()}>
                    <Send size={14} /> Send
                  </Button>
                </div>
              </div>
            </>
          )}
        </Card>

        {/* ---- User info ---- */}
        <Card className="admin-scroll min-h-0 p-4">
          <h3 className="font-display text-base font-semibold">User info</h3>
          {!selectedId ? (
            <p className="mt-2 text-sm text-text-secondary">Select a conversation.</p>
          ) : (
            <>
              <dl className="mt-3 space-y-2 text-[13px]">
                {([
                  ["Name", info.user_name],
                  ["Email", info.user_email],
                  ["User ID", selectedId],
                  ["Registration IP", info.registration_ip],
                  ["Last seen IP", info.last_seen_ip],
                  ["Location", geoText(info)],
                  ["Device", deviceText(info.last_device)],
                ] as Array<[string, unknown]>).map(([k, v]) => (
                  <div key={k} className="border-b border-border pb-2">
                    <dt className="text-text-secondary">{k}</dt>
                    <dd className="mt-0.5 font-mono text-[12px] break-all">{dash(v)}</dd>
                  </div>
                ))}
              </dl>
              <Button variant="outline" className="mt-4 w-full justify-center"
                onClick={() => navigate(`users?user=${encodeURIComponent(selectedId)}`)}>
                <ExternalLink size={13} /> Open full user detail
              </Button>
              <p className="mt-3 text-xs leading-relaxed text-text-secondary">
                IP/device/geo help spot account sharing or abuse. Passwords are
                hashed and never shown anywhere in admin.
              </p>
            </>
          )}
        </Card>
      </div>
    </div>
  );
}
