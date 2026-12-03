// 会话页：只读查看手机端保存的对话，确认两端看到的是同一份会话。
import { useCallback, useEffect, useState } from "react";
import { api, type MobileSession } from "../../shared/api";
import { PageActions } from "../../shell/PageActions";
import { PageContent } from "../../shell/layout/PageContent";
import { Button } from "../../shared/ui/Button";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./SessionsPage.module.scss";

export function SessionsPage() {
  const message = useMessage();
  const [sessions, setSessions] = useState<MobileSession[] | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const value = await api.mobileSessions();
      setSessions(Array.isArray(value) ? value : []);
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause));
    }
  }, [message]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const content = (
    <div className={styles.page}>
      <PageActions>
        <Button onClick={() => void refresh()}>{t("刷新")}</Button>
      </PageActions>
      <TitledCard title={t("手机会话")}>
        <div className={styles.list}>
          {(sessions ?? []).map((session: MobileSession) => {
            const open = expanded === session.id;
            return (
              <div className={styles.item} key={session.id} data-open={open}>
                <button
                  type="button"
                  className={styles.row}
                  onClick={() => setExpanded(open ? null : session.id)}
                >
                  <span className={styles.title}>{session.title}</span>
                  <span className={styles.meta}>
                    {session.agent?.label ?? t("未选择 Agent")} / {session.messages.length}{" "}
                    {t("条消息")} / {new Date(session.updatedAt).toLocaleString()}
                  </span>
                </button>
                {open && (
                  <div className={styles.messages}>
                    {session.messages.map((entry, index) => (
                      <div className={styles.message} key={index} data-role={entry.role}>
                        <span className={styles.role}>
                          {entry.role === "user" ? t("用户") : t("助手")}
                        </span>
                        <p>{entry.content}</p>
                      </div>
                    ))}
                    {session.messages.length === 0 && (
                      <p className={styles.empty}>{t("暂无消息")}</p>
                    )}
                  </div>
                )}
              </div>
            );
          })}
          {sessions && sessions.length === 0 && (
            <p className={styles.empty}>
              {t("还没有手机会话。在手机端发起对话后会出现在这里。")}
            </p>
          )}
        </div>
      </TitledCard>
    </div>
  );

  return (
    <PageContent
      title={t("会话")}
      sections={[{ key: "sessions", estimatedHeight: 480, content }]}
    />
  );
}