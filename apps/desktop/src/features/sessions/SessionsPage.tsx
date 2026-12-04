// 会话页：按 Agent 分类展示本应用与本机检测到的全部 Agent 会话。
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  api,
  type SessionGroup,
  type SessionList,
  type SessionView,
} from "../../shared/api";
import { PageActions } from "../../shell/PageActions";
import { PageContent } from "../../shell/layout/PageContent";
import { Button } from "../../shared/ui/Button";
import { ConfirmDialog } from "../../shared/ui/ConfirmDialog";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./SessionsPage.module.scss";

const RECENT_MESSAGES = 20;

function badgeText(agent: SessionView["agent"]) {
  const known: Record<string, string> = {
    claude: "CL",
    codex: "CX",
    cursor: "CU",
    gemini: "GE",
    antigravity: "AG",
    opencode: "OP",
    pi: "PI",
    omp: "OM",
    droid: "DR",
    grok: "GK",
    cline: "CN",
    qoder: "QD",
    workbuddy: "WB",
    codebuddy: "CB",
    zcode: "ZC",
    acp: "AC",
    byok: "BY",
  };
  const knownText = known[agent.iconKey];
  if (knownText) return knownText;
  const initials = agent.label.replace(/[^A-Za-z0-9]/g, "").slice(0, 2).toUpperCase();
  return initials || "AG";
}

function categoryLabel(category: string) {
  switch (category) {
    case "ide": return "IDE";
    case "desktop": return t("桌面应用");
    default: return t("命令行");
  }
}

function sourceLabel(source: string, agent: SessionView["agent"]) {
  return source === "mobile" ? t("本机应用") : agent.label;
}

export function SessionsPage() {
  const message = useMessage();
  const [data, setData] = useState<SessionList | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [showAll, setShowAll] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<SessionView | null>(null);
  const [busy, setBusy] = useState(false);

  const report = (cause: unknown) =>
    message(cause instanceof Error ? cause.message : String(cause));

  const refresh = useCallback(async () => {
    try {
      setData(await api.sessions(showAll ? undefined : 7));
    } catch (cause) {
      report(cause);
    }
  }, [message, showAll]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const sessionsByKind = useMemo(() => {
    const map = new Map<string, SessionView[]>();
    for (const session of data?.sessions ?? []) {
      const list = map.get(session.agent.kind);
      if (list) list.push(session);
      else map.set(session.agent.kind, [session]);
    }
    return map;
  }, [data]);

  const toggleGroup = (kind: string) => {
    setCollapsed((current) => {
      const next = new Set(current);
      if (next.has(kind)) next.delete(kind);
      else next.add(kind);
      return next;
    });
  };

  const remove = async (session: SessionView) => {
    setPendingDelete(null);
    setBusy(true);
    try {
      await api.deleteSession(session.id);
      if (expanded === session.id) setExpanded(null);
      message(t("会话已删除"));
      await refresh();
    } catch (cause) {
      report(cause);
    } finally {
      setBusy(false);
    }
  };

  const groups = data?.groups ?? [];

  const renderSession = (session: SessionView) => {
    const open = expanded === session.id;
    const messages = session.messages.slice(-RECENT_MESSAGES);
    return (
      <div className={styles.item} key={session.id} data-open={open}>
        <div className={styles.row}>
          <button
            type="button"
            className={styles.main}
            onClick={() => setExpanded(open ? null : session.id)}
          >
            <span className={styles.badge} data-kind={session.agent.iconKey}>
              {badgeText(session.agent)}
            </span>
            <span className={styles.text}>
              <span className={styles.title}>{session.title || t("未命名会话")}</span>
              <span className={styles.meta}>
                {categoryLabel(session.agent.category)} / {sourceLabel(session.source, session.agent)} / {new Date(session.updatedAtMs).toLocaleString()}
              </span>
            </span>
          </button>
          {session.readOnly ? (
            <span className={styles.readOnly}>{t("只读")}</span>
          ) : (
            <Button size="small" disabled={busy} onClick={() => setPendingDelete(session)}>
              {t("删除")}
            </Button>
          )}
        </div>
        {open && (
          <div className={styles.messages}>
            {session.path && <code className={styles.path}>{session.path}</code>}
            {session.readOnly && (
              <p className={styles.note}>{t("外部会话为只读，删除不会移除本地文件。")}</p>
            )}
            {session.messages.length > messages.length && (
              <p className={styles.note}>
                {t("仅显示最近 {count} 条消息。", { count: messages.length })}
              </p>
            )}
            {messages.map((entry, index) => (
              <div className={styles.message} key={index} data-role={entry.role}>
                <span className={styles.role}>
                  {entry.role === "user" ? t("用户") : t("助手")}
                </span>
                <p>{entry.content}</p>
              </div>
            ))}
            {messages.length === 0 && (
              <p className={styles.empty}>
                {session.readOnly ? t("外部会话只读，未读取到消息内容。") : t("暂无消息")}
              </p>
            )}
          </div>
        )}
      </div>
    );
  };

  const content = (
    <div className={styles.page}>
      <PageActions>
        <Button disabled={busy} onClick={() => setShowAll((current) => !current)}>
          {showAll ? t("最近 7 天") : t("显示全部")}
        </Button>
        <Button disabled={busy} onClick={() => void refresh()}>{t("刷新")}</Button>
      </PageActions>

      <TitledCard
        title={showAll ? t("全部会话") : t("最近 7 天的会话")}
        action={<span className={styles.count}>{t("{count} 个会话", { count: data?.sessions.length ?? 0 })}</span>}
      >
        <div className={styles.list}>
          {groups.map((group: SessionGroup) => {
            const isCollapsed = collapsed.has(group.agent.kind);
            const sessions = sessionsByKind.get(group.agent.kind) ?? [];
            return (
              <section className={styles.group} key={group.agent.kind}>
                <button
                  type="button"
                  className={styles.groupRow}
                  onClick={() => toggleGroup(group.agent.kind)}
                >
                  <span className={styles.badge} data-kind={group.agent.iconKey}>
                    {badgeText(group.agent)}
                  </span>
                  <span className={styles.groupText}>
                    <span className={styles.groupName}>{group.agent.label}</span>
                    <span className={styles.meta}>
                      {categoryLabel(group.agent.category)} / {t("{count} 个会话", { count: group.count })} / {new Date(group.updatedAtMs).toLocaleString()}
                    </span>
                  </span>
                  <span className={styles.toggle}>{isCollapsed ? "+" : "-"}</span>
                </button>
                {!isCollapsed && sessions.map(renderSession)}
              </section>
            );
          })}
          {data && groups.length === 0 && (
            <p className={styles.empty}>
              {showAll
                ? t("还没有任何会话。")
                : t("最近 7 天没有会话，切换到显示全部查看全部会话。")}
            </p>
          )}
        </div>
      </TitledCard>

      <ConfirmDialog
        open={pendingDelete !== null}
        title={t("删除会话")}
        busy={busy}
        onCancel={() => setPendingDelete(null)}
        onConfirm={() => pendingDelete && void remove(pendingDelete)}
      >
        {pendingDelete && (
          <p>{t("删除会话「{title}」？", { title: pendingDelete.title || t("未命名会话") })}</p>
        )}
      </ConfirmDialog>
    </div>
  );

  return (
    <PageContent
      title={t("会话")}
      sections={[{ key: "sessions", estimatedHeight: 560, content }]}
    />
  );
}
