import { useEffect, useState } from "react";
import { api } from "../../shared/api";
import { Modal } from "../../shared/ui/Modal";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./CommitSettingsCard.module.scss";

function errorText(cause: unknown) {
  return cause instanceof Error ? cause.message : String(cause);
}

export function SystemPromptSettingsCard() {
  const message = useMessage();
  const [prompt, setPrompt] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let active = true;
    void api.systemPrompt()
      .then((view) => { if (active) setPrompt(view.prompt); })
      .catch((cause) => { if (active) message(errorText(cause)); });
    return () => { active = false; };
  }, [message]);

  const openEditor = () => {
    setDraft(prompt ?? "");
    setOpen(true);
  };
  const save = async () => {
    setSaving(true);
    try {
      const saved = await api.setSystemPrompt({ prompt: draft });
      setPrompt(saved.prompt);
      setOpen(false);
      message(t("全局系统提示词已保存"));
    } catch (cause) {
      message(errorText(cause));
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <TitledCard
        title={t("全局系统提示词")}
        action={<button type="button" className={styles.textButton} disabled={prompt === null} onClick={openEditor}>{t("编辑")}</button>}
      >
        <div className={styles.content}>
          <div className={styles.row}>
            <div className={styles.details}>
              <strong>{t("附加系统指令")}</strong>
              <small>
                {prompt
                  ? t("追加到每个 Agent 回合的系统指令末尾；留空表示不附加。")
                  : t("加载中…")}
              </small>
            </div>
            <span className={styles.value}>
              {prompt ? (prompt.trim() ? t("已启用") : t("未设置")) : t("加载中…")}
            </span>
          </div>
        </div>
      </TitledCard>

      <Modal
        open={open}
        title={t("全局系统提示词")}
        wide
        fullHeight
        busy={saving}
        onClose={() => setOpen(false)}
        onSubmit={() => void save()}
        submitLabel={t("保存")}
        closeLabel={t("取消")}
      >
        <textarea
          className={styles.promptEditor}
          value={draft}
          spellCheck={false}
          aria-label={t("全局系统提示词")}
          placeholder={t("追加到每个 Agent 回合的系统指令末尾；留空表示不附加。")}
          onChange={(event) => setDraft(event.target.value)}
        />
      </Modal>
    </>
  );
}
