// ACP 页：展示检测到的 Agent 与用户自定义 Agent；启动与停止属于手机端会话流程。
import { useCallback, useEffect, useState } from "react";
import { api, type AcpAgent, type AcpAgents, type AcpAgentInput } from "../../shared/api";
import { PageActions } from "../../shell/PageActions";
import { PageContent } from "../../shell/layout/PageContent";
import { Button } from "../../shared/ui/Button";
import { ConfirmDialog } from "../../shared/ui/ConfirmDialog";
import { FormField, TextInput } from "../../shared/ui/FormControls";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./AcpPage.module.scss";

interface FormState {
  id: string;
  label: string;
  command: string;
  args: string;
}

const EMPTY_FORM: FormState = { id: "", label: "", command: "", args: "" };

export function AcpPage() {
  const message = useMessage();
  const [data, setData] = useState<AcpAgents | null>(null);
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState<FormState>(EMPTY_FORM);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [pendingDelete, setPendingDelete] = useState<AcpAgent | null>(null);

  const report = (cause: unknown) =>
    message(cause instanceof Error ? cause.message : String(cause));

  const load = useCallback(async () => {
    try {
      setData(await api.acpAgents());
    } catch (cause) {
      report(cause);
    }
  }, [message]);

  useEffect(() => {
    void load();
  }, [load]);

  const run = async (action: () => Promise<AcpAgents>) => {
    setBusy(true);
    try {
      setData(await action());
    } catch (cause) {
      report(cause);
    } finally {
      setBusy(false);
    }
  };

  const resetForm = () => {
    setForm(EMPTY_FORM);
    setEditingId(null);
  };

  const edit = (agent: AcpAgent) => {
    setEditingId(agent.id);
    setForm({
      id: agent.id,
      label: agent.label,
      command: agent.command,
      args: agent.args.join(" "),
    });
  };

  const save = async () => {
    const input: AcpAgentInput = {
      id: form.id.trim(),
      label: form.label.trim(),
      command: form.command.trim(),
      args: form.args.split(/\s+/).filter(Boolean),
    };
    if (!input.id || !input.label || !input.command) {
      message(t("ID、名称和命令不能为空"));
      return;
    }
    await run(async () => {
      const value = await api.saveAcpAgent(input);
      resetForm();
      message(t("自定义 ACP Agent 已保存"));
      return value;
    });
  };

  const remove = async (agent: AcpAgent) => {
    setPendingDelete(null);
    await run(async () => {
      const value = await api.deleteAcpAgent(agent.id);
      if (editingId === agent.id) resetForm();
      message(t("自定义 ACP Agent 已删除"));
      return value;
    });
  };

  const agents = data?.agents ?? [];

  const content = (
    <div className={styles.page}>
      <PageActions>
        <Button disabled={busy} onClick={() => void load()}>{t("刷新")}</Button>
      </PageActions>

      <TitledCard title={t("本机 ACP Agent")}>
        <div className={styles.agentList}>
          {agents.map((agent: AcpAgent) => (
            <div
              className={styles.agentRow}
              key={agent.id}
              data-available={agent.available}
              data-editing={agent.id === editingId}
            >
              <span className={styles.agentName}>
                {agent.label}
                <span className={styles.source}>{agent.source === "Custom" ? t("自定义") : agent.source}</span>
              </span>
              <code className={styles.command}>
                {agent.command} {agent.args.join(" ")}
              </code>
              <span className={styles.state}>
                {agent.available ? t("可用") : t("未找到")}
              </span>
              <span className={styles.actions}>
                {agent.custom && (
                  <>
                    <Button size="small" disabled={busy} onClick={() => edit(agent)}>{t("编辑")}</Button>
                    <Button size="small" disabled={busy} onClick={() => setPendingDelete(agent)}>{t("删除")}</Button>
                  </>
                )}
              </span>
            </div>
          ))}
          {data && agents.length === 0 && (
            <p className={styles.empty}>
              {t("未找到 ACP Agent。安装任意一个支持 ACP 的 CLI（如 OpenCode、Cline），或在 JetBrains / Zed 中配置 agent_servers 后重新检测。")}
            </p>
          )}
        </div>
        <p className={styles.hint}>
          {t("ACP 现在由手机端按会话启动。桌面端只维护可用的 Agent 列表。")}
        </p>
      </TitledCard>

      <TitledCard title={editingId ? t("编辑自定义 Agent") : t("添加自定义 Agent")}>
        <div className={styles.form}>
          <FormField label="ID">
            <TextInput
              value={form.id}
              disabled={editingId !== null}
              placeholder="my-agent"
              onChange={(event) => setForm({ ...form, id: event.target.value })}
            />
          </FormField>
          <FormField label={t("名称")}>
            <TextInput
              value={form.label}
              placeholder="My Agent"
              onChange={(event) => setForm({ ...form, label: event.target.value })}
            />
          </FormField>
          <FormField label={t("命令")}>
            <TextInput
              value={form.command}
              placeholder="opencode acp"
              onChange={(event) => setForm({ ...form, command: event.target.value })}
            />
          </FormField>
          <FormField label={t("参数（空格分隔）")}>
            <TextInput
              value={form.args}
              placeholder="--profile acp"
              onChange={(event) => setForm({ ...form, args: event.target.value })}
            />
          </FormField>
        </div>
        <div className={styles.formActions}>
          <Button variant="primary" disabled={busy} onClick={() => void save()}>
            {t("保存")}
          </Button>
          {editingId !== null && (
            <Button disabled={busy} onClick={resetForm}>{t("取消")}</Button>
          )}
        </div>
      </TitledCard>

      <ConfirmDialog
        open={pendingDelete !== null}
        title={t("删除自定义 Agent")}
        busy={busy}
        onCancel={() => setPendingDelete(null)}
        onConfirm={() => pendingDelete && void remove(pendingDelete)}
      >
        {pendingDelete && (
          <p>{t("删除自定义 ACP Agent「{label}」？", { label: pendingDelete.label })}</p>
        )}
      </ConfirmDialog>
    </div>
  );

  return (
    <PageContent
      title="ACP"
      sections={[{ key: "acp", estimatedHeight: 560, content }]}
    />
  );
}
