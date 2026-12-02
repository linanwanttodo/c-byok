import { useEffect, useState } from "react";
import { api, type SystemPromptOptions } from "../../shared/api";
import { Button } from "../../shared/ui/Button";
import { useMessage } from "../../shared/ui/message";
import styles from "./PluginSystemPromptPanel.module.scss";

const EMPTY: SystemPromptOptions = {
  system_prompt: "",
  override: true,
  position: "append",
  agents: [],
  models: [],
};

export function SystemPromptPluginPanel() {
  const message = useMessage();
  const [loaded, setLoaded] = useState<SystemPromptOptions | null>(null);
  const [prompt, setPrompt] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let active = true;
    void api.systemPromptOptions()
      .then((options) => {
        if (!active) return;
        setLoaded(options);
        setPrompt(options.system_prompt);
      })
      .catch((cause) => {
        if (active) message(cause instanceof Error ? cause.message : String(cause));
      });
    return () => { active = false; };
  }, [message]);

  const save = async () => {
    setSaving(true);
    try {
      const saved = await api.setSystemPromptOptions({
        ...EMPTY,
        system_prompt: prompt,
      });
      setLoaded(saved);
      setPrompt(saved.system_prompt);
      message(t("系统提示词已保存，下一回合生效"));
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause), { duration: 5000 });
    } finally {
      setSaving(false);
    }
  };

  if (loaded === null) {
    return <div className={styles.loading}>{t("加载中…")}</div>;
  }

  return <div className={styles.panel}>
    <label className={styles.promptField}>
      <span>{t("系统提示词")}</span>
      <textarea
        value={prompt}
        spellCheck={false}
        aria-label={t("系统提示词")}
        placeholder={t("这段提示词会追加到 Agent 的系统提示词之后；留空表示不添加。")}
        onChange={(event) => setPrompt(event.target.value)}
      />
    </label>
    <div className={styles.footer}>
      <Button variant="primary" disabled={saving} onClick={() => void save()}>
        {saving ? t("保存中…") : t("保存")}
      </Button>
    </div>
  </div>;
}
