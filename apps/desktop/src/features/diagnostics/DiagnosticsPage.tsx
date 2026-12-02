import { useCallback, useEffect, useState } from "react";
import { PageActions } from "../../shell/PageActions";
import { PageContent } from "../../shell/layout/PageContent";
import { Card } from "../../shared/ui/Card";
import controls from "../../shared/ui/Controls.module.scss";
import { Icon } from "../../shared/ui/Icon";
import { refreshIcon } from "../../shared/ui/icons";
import { useMessage } from "../../shared/ui/message";
import {
  dismissDiagnosticsReport,
  getDiagnosticsReport,
  listDiagnosticsReports,
} from "../../shared/diagnostics/api";
import type {
  DiagnosticsReportDetail,
  DiagnosticsReportSummary,
} from "../../shared/diagnostics/types";
import styles from "./DiagnosticsPage.module.scss";

export function DiagnosticsPage() {
  const message = useMessage();
  const [reports, setReports] = useState<DiagnosticsReportSummary[]>([]);
  const [details, setDetails] = useState<Map<string, DiagnosticsReportDetail>>(() => new Map());
  const [selected, setSelected] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const report = (cause: unknown) => message(cause instanceof Error ? cause.message : String(cause));

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setReports(await listDiagnosticsReports());
    } catch (cause) {
      report(cause);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const open = async (id: string) => {
    setSelected((current) => current === id ? null : id);
    if (details.has(id)) return;
    try {
      const detail = await getDiagnosticsReport(id);
      setDetails((current) => new Map(current).set(id, detail));
    } catch (cause) {
      report(cause);
    }
  };

  const dismiss = async (id: string) => {
    try {
      await dismissDiagnosticsReport(id);
      setReports((current) => current.filter((entry) => entry.reportId !== id));
      setSelected(null);
    } catch (cause) {
      report(cause);
    }
  };

  const copy = async (detail: DiagnosticsReportDetail) => {
    try {
      await navigator.clipboard.writeText(detail.issueBody);
      message(t("报告已复制"));
    } catch (cause) {
      report(cause);
    }
  };

  const content = reports.length === 0
    ? <div className={styles.empty}>
        <strong>{loading ? t("正在加载…") : t("没有诊断报告")}</strong>
        {!loading && <span>{t("运行失败和被忽略的错误会自动记录在这里。")}</span>}
      </div>
    : <div className={styles.list}>
        {reports.map((entry) => {
          const detail = details.get(entry.reportId);
          const expanded = selected === entry.reportId;
          return <Card className={styles.report} key={entry.reportId}>
            <button
              type="button"
              className={styles.heading}
              aria-expanded={expanded}
              onClick={() => void open(entry.reportId)}
            >
              <span className={styles.severity} data-severity={entry.severity}>{entry.code}</span>
              <span className={styles.summary}>{entry.summary}</span>
              <span className={styles.meta}>{entry.occurrences} · {new Date(entry.lastSeen).toLocaleString()}</span>
            </button>
            {expanded && <div className={styles.detail}>
              {detail
                ? <>
                    <pre className={styles.body}>{detail.issueBody}</pre>
                    <div className={styles.actions}>
                      <button type="button" className={controls.secondary} onClick={() => void copy(detail)}>{t("复制报告")}</button>
                      <button type="button" className={controls.secondary} onClick={() => void dismiss(entry.reportId)}>{t("删除报告")}</button>
                    </div>
                  </>
                : <small className={styles.hint}>{t("正在加载报告…")}</small>}
            </div>}
          </Card>;
        })}
      </div>;

  return <>
    <PageActions>
      <button type="button" className={controls.iconButton} aria-label={t("刷新")} disabled={loading} onClick={() => void load()}>
        <Icon className={loading ? controls.spin : ""} icon={refreshIcon} size="1.1em" />
      </button>
    </PageActions>
    <PageContent
      title={t("诊断报告")}
      sections={[{ key: "diagnostics", estimatedHeight: 420, content }]}
    />
  </>;
}
