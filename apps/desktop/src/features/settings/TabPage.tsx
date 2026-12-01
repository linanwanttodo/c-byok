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
  const [tabDraft, setTabDraft] = useState<TabSettings>({ mode: "public", address: "" });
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
      if (tabDraft.mode === "custom" && !tabDraft.address.trim()) throw new Error(t("TAB 服务地址不能为空"));
      setSavingTab(true);
      const saved = await api.setTabSettings({ ...tabDraft, address: tabDraft.address.trim() });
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
      <TitledCard title={t("自部署说明")}>
        <div className={styles.settingRow}>
          <div>
            <strong>{t("cursor-tab-server 自定义模式")}</strong>
            <small>
              {t("选择“自定义”并填写你自部署的 cursor-tab-server 地址；服务只需兼容 Cursor 的 TAB 接口路径，原始接口路径会追加到该地址之后。")}
            </small>
          </div>
        </div>
      </TitledCard>
    </div>
  );
  return <PageContent title={t("TAB 补全")} sections={[{ key: "tab", estimatedHeight: 400, content }]} />;
}
