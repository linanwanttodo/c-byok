import { useEffect, useState } from "react";
import { api, type TabSettings } from "../../shared/api";
import { PageContent } from "../../shell/layout/PageContent";
import { TabSettingsCard } from "./TabSettingsCard";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import styles from "./SettingsPage.module.scss";

export function TabPage() {
  const message = useMessage();
  const [tabSettings, setTabSettings] = useState<TabSettings | null>(null);
  const [tabDraft, setTabDraft] = useState<TabSettings>({ mode: "direct", fim_base_url: "https://api.deepseek.com/beta", fim_api_key: "", fim_model: "deepseek-flash", fim_max_tokens: 128, fim_temperature: 0.2 });
  const [editingTab, setEditingTab] = useState(false);
  const [savingTab, setSavingTab] = useState(false);
  useEffect(() => {
    const report = (cause: unknown) => message(cause instanceof Error ? cause.message : String(cause));
    void api.tabSettings().then((next) => {
      setTabSettings(next);
      setTabDraft(next);
    }).catch(report);
  }, [message]);

  const editTab = () => {
    if (!tabSettings) return;
    setTabDraft(tabSettings);
    setEditingTab(true);
  };
  const cancelTabEdit = () => {
    if (tabSettings) setTabDraft(tabSettings);
    setEditingTab(false);
  };
  const saveTab = async () => {
    try {
      if (tabDraft.mode === "fim" && (!tabDraft.fim_base_url.trim() || !tabDraft.fim_model.trim())) throw new Error(t("FIM 服务地址和模型不能为空"));
      setSavingTab(true);
      const saved = await api.setTabSettings({ ...tabDraft, fim_base_url: tabDraft.fim_base_url.trim(), fim_api_key: tabDraft.fim_api_key.trim(), fim_model: tabDraft.fim_model.trim() });
      setTabSettings(saved);
      setTabDraft(saved);
      setEditingTab(false);
      message(t("TAB 设置已保存"));
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setSavingTab(false);
    }
  };
  const content = (
    <div className={styles.page}>
      <TabSettingsCard settings={tabSettings} draft={tabDraft} editing={editingTab} saving={savingTab} onDraftChange={setTabDraft} onEdit={editTab} onCancel={cancelTabEdit} onSave={() => void saveTab()} />
      <TitledCard title={t("FIM 说明")}>
        <div className={styles.settingRow}>
          <div>
            <strong>{t("直连与 FIM 自定义")}</strong>
            <small>
              {t("直连把 TAB 请求原样交给 Cursor 官方服务，使用当前 Cursor 账号。FIM 自定义由本地服务接管 TAB，调用你配置的 completions 服务（默认 DeepSeek），补全内容直接显示在 Cursor 编辑器底部。")}
            </small>
          </div>
        </div>
      </TitledCard>
    </div>
  );
  return <PageContent title={t("TAB 补全")} sections={[{ key: "tab", estimatedHeight: 400, content }]} />;
}
