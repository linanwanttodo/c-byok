// 脱敏页：开关、数据流示意与脱敏次数统计。
import { useCallback, useEffect, useState } from "react";
import { api, type RedactState } from "../../shared/api";
import { PageContent } from "../../shell/layout/PageContent";
import { Switch } from "../../shared/ui/Switch";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./RedactPage.module.scss";

function Line({ caption }: { caption: string }) {
  return (
    <div className={styles.lineBox}>
      <div className={styles.line}>
        <span className={styles.dot} />
        <span className={styles.dot} data-delay="true" />
      </div>
      <span className={styles.caption}>{caption}</span>
    </div>
  );
}

export function RedactPage() {
  const message = useMessage();
  const [state, setState] = useState<RedactState | null>(null);
  const [busy, setBusy] = useState(false);

  const report = (cause: unknown) =>
    message(cause instanceof Error ? cause.message : String(cause));

  const refresh = useCallback(async () => {
    try {
      setState(await api.redactSettings());
    } catch (cause) {
      report(cause);
    }
  }, [message]);

  useEffect(() => {
    void refresh();
    // 脱敏发生在模型请求路径上；轮询让计数在对话时实时增长。
    const timer = setInterval(() => {
      void api.redactSettings().then(setState).catch(() => undefined);
    }, 5000);
    return () => clearInterval(timer);
  }, [refresh]);

  const toggle = async (enabled: boolean) => {
    setBusy(true);
    try {
      setState(await api.setRedactEnabled(enabled));
    } catch (cause) {
      report(cause);
    } finally {
      setBusy(false);
    }
  };

  const byKind = Object.entries(state?.by_kind ?? {}).sort(
    (left, right) => right[1] - left[1],
  );

  const content = (
    <div className={styles.page}>
      <TitledCard title={t("出站脱敏")}>
        <div className={styles.toggleRow}>
          <div>
            <strong>{state?.enabled ? t("已开启") : t("已关闭")}</strong>
            <p className={styles.hint}>
              {t("开启后，发往模型厂商的手机号、密钥、密码等会替换为占位符；模型回复中的占位符再还原为原值，Agent 看到的内容保持不变。")}
            </p>
          </div>
          <Switch
            checked={state?.enabled ?? false}
            label={t("出站脱敏")}
            disabled={busy || state === null}
            onChange={(enabled) => void toggle(enabled)}
          />
        </div>

        <div className={styles.diagram}>
          <div className={styles.flow}>
            <span className={styles.node}>Agent</span>
            <Line caption={t("原值：手机号 / 密钥 / 密码")} />
            <span className={styles.node}>{t("BYOK 脱敏")}</span>
          </div>
          <div className={styles.flow}>
            <span className={styles.node}>{t("BYOK 脱敏")}</span>
            <Line caption="{{PHONE_xxxxxxxx}} / {{API_KEY_xxxxxxxx}}" />
            <span className={styles.node}>{t("模型厂商")}</span>
          </div>
        </div>
      </TitledCard>

      <TitledCard title={t("脱敏次数")}>
        <div className={styles.total}>
          <span className={styles.totalValue}>{state?.total ?? 0}</span>
          <span className={styles.totalLabel}>{t("本次运行累计")}</span>
        </div>
        {byKind.length > 0 ? (
          <div className={styles.kinds}>
            {byKind.map(([kind, count]) => (
              <span className={styles.kind} key={kind}>
                {kind}
                <strong>{count}</strong>
              </span>
            ))}
          </div>
        ) : (
          <p className={styles.hint}>{t("还没有脱敏记录。发起一次包含手机号或密钥的对话即可看到统计。")}</p>
        )}
      </TitledCard>
    </div>
  );

  return (
    <PageContent
      title={t("脱敏")}
      sections={[{ key: "redact", estimatedHeight: 480, content }]}
    />
  );
}
