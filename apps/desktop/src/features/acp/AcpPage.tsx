// ACP 页：检测本机可用的 ACP Agent，选择启动命令并启动/停止宿主进程。
import { useCallback, useEffect, useState } from "react";
import { api, type AcpAgent, type AcpAgents, type AcpStatus } from "../../shared/api";
import { PageActions } from "../../shell/PageActions";
import { PageContent } from "../../shell/layout/PageContent";
import { Button } from "../../shared/ui/Button";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./AcpPage.module.scss";

export function AcpPage() {
  const message = useMessage();
  const [data, setData] = useState<AcpAgents | null>(null);
  const [status, setStatus] = useState<AcpStatus | null>(null);
  const [busy, setBusy] = useState(false);

  const report = (cause: unknown) =>
    message(cause instanceof Error ? cause.message : String(cause));

  const refresh = useCallback(async () => {
    try {
      const [agents, current] = await Promise.all([api.acpAgents(), api.acpStatus()]);
      setData(agents);
      setStatus(current);
    } catch (cause) {
      report(cause);
    }
  }, [message]);

  useEffect(() => {
    void refresh();
    // 手机端也能启动 Agent；定期刷新运行状态，桌面端保持同步。
    const timer = setInterval(() => {
      void api.acpStatus().then(setStatus).catch(() => undefined);
    }, 5000);
    return () => clearInterval(timer);
  }, [refresh]);

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await action();
      await refresh();
    } catch (cause) {
      report(cause);
    } finally {
      setBusy(false);
    }
  };

  const selected =
    data?.agents.find((agent: AcpAgent) => agent.id === data.selected_id) ?? null;
  const running = status?.running === true;

  const content = (
    <div className={styles.page}>
      <PageActions>
        <Button onClick={() => void run(() => Promise.resolve())}>{t("重新检测")}</Button>
      </PageActions>

      <TitledCard title={t("本机 ACP Agent")}>
        <div className={styles.agentList}>
          {(data?.agents ?? []).map((agent: AcpAgent) => {
            const isSelected = agent.id === data?.selected_id;
            return (
              <button
                type="button"
                key={agent.id}
                className={styles.agentRow}
                data-selected={isSelected}
                data-available={agent.available}
                onClick={() => void run(() => api.selectAcpAgent(agent.id))}
                disabled={busy || !agent.available}
              >
                <span className={styles.agentName}>
                  {agent.label}
                  <span className={styles.source}>{agent.source}</span>
                </span>
                <code className={styles.command}>
                  {agent.command} {agent.args.join(" ")}
                </code>
                <span className={styles.state}>
                  {isSelected
                    ? t("已选择")
                    : agent.available
                      ? t("选择")
                      : t("未找到")}
                </span>
              </button>
            );
          })}
          {data && data.agents.length === 0 && (
            <p className={styles.empty}>
              {t("未找到 ACP Agent。安装任意一个支持 ACP 的 CLI（如 OpenCode、Cline），或在 JetBrains / Zed 中配置 agent_servers 后重新检测。")}
            </p>
          )}
        </div>
      </TitledCard>

      <TitledCard
        title={t("运行状态")}
        action={
          <div className={styles.runActions}>
            <Button
              variant="primary"
              disabled={busy || running || !selected}
              onClick={() => void run(() => api.startAcp())}
            >
              {t("启动")}
            </Button>
            <Button disabled={busy || !running} onClick={() => void run(() => api.stopAcp())}>
              {t("停止")}
            </Button>
          </div>
        }
      >
        <div className={styles.status}>
          <span className={styles.statusDot} data-running={running} />
          <span>{running ? t("已启动") : t("未启动")}</span>
        </div>
        <div className={styles.field}>
          <span className={styles.label}>{t("启动命令")}</span>
          <code>{status?.configured ?? t("未选择")}</code>
        </div>
        <p className={styles.hint}>
          {t("ACP Agent 启动后，手机端通过「移动端」网关遥控对话；桌面端只负责拉起进程和转发协议。")}
        </p>
      </TitledCard>
    </div>
  );

  return (
    <PageContent
      title="ACP"
      sections={[{ key: "acp", estimatedHeight: 480, content }]}
    />
  );
}
