import cursorIconUrl from "../../shared/assets/icons/cursor.svg";
import type { TabMode, TabSettings } from "../../shared/api";
import { Button } from "../../shared/ui/Button";
import { SecretTextInput, TextInput } from "../../shared/ui/FormControls";
import { Icon } from "../../shared/ui/Icon";
import { Select } from "../../shared/ui/Select";
import { TitledCard } from "../../shared/ui/TitledCard";
import styles from "./TabSettingsCard.module.scss";

export function TabSettingsCard({
  settings,
  draft,
  editing,
  saving,
  onDraftChange,
  onEdit,
  onCancel,
  onSave,
}: {
  settings: TabSettings | null;
  draft: TabSettings;
  editing: boolean;
  saving: boolean;
  onDraftChange: (settings: TabSettings) => void;
  onEdit: () => void;
  onCancel: () => void;
  onSave: () => void;
}) {
  const modeLabel = (mode: TabMode) => mode === "direct" ? t("直连") : t("FIM 自定义");
  const action = editing ? (
    <div className={styles.actionGroup}>
      <Button size="small" disabled={saving} onClick={onCancel}>{t("取消")}</Button>
      <Button variant="primary" size="small" disabled={saving} onClick={onSave}>{saving ? t("保存中…") : t("保存")}</Button>
    </div>
  ) : (
    <button type="button" className={styles.headerAction} disabled={!settings} onClick={onEdit}>{t("编辑")}</button>
  );

  return <TitledCard
    title={<div className={styles.title}><Icon src={cursorIconUrl} size="1.1em" /><span>{t("TAB 设置")}</span></div>}
    action={action}
  >
    <div className={styles.content}>
      {editing ? <>
        <div className={styles.row}>
          <div className={styles.description}>
            <strong>{t("TAB 选择")}</strong>
            <small>{t("直连使用当前 Cursor 账号；FIM 使用你自己配置的补全服务。")}</small>
          </div>
          <div className={styles.control}><Select
            value={draft.mode}
            ariaLabel={t("TAB 选择")}
            options={[
              { value: "direct", label: t("直连") },
              { value: "fim", label: t("FIM 自定义") },
            ]}
            onChange={(mode) => onDraftChange({ ...draft, mode: mode as TabMode })}
          /></div>
        </div>
        {draft.mode === "fim" && <>
          <div className={styles.row}>
            <div className={styles.description}>
              <strong>{t("FIM 服务地址")}</strong>
              <small>{t("OpenAI 兼容的 completions 基础地址，请求时会追加 /completions。DeepSeek 使用 https://api.deepseek.com/beta。")}</small>
            </div>
            <div className={styles.control}><TextInput
              value={draft.fim_base_url}
              placeholder="https://api.deepseek.com/beta"
              aria-label={t("FIM 服务地址")}
              onChange={(event) => onDraftChange({ ...draft, fim_base_url: event.target.value })}
            /></div>
          </div>
          <div className={styles.row}>
            <div className={styles.description}>
              <strong>{t("FIM API 密钥")}</strong>
              <small>{t("只用于补全服务；留空表示服务端不需要鉴权。")}</small>
            </div>
            <div className={styles.control}><SecretTextInput
              value={draft.fim_api_key}
              placeholder={t("可留空")}
              aria-label={t("FIM API 密钥")}
              onChange={(event) => onDraftChange({ ...draft, fim_api_key: event.target.value })}
            /></div>
          </div>
          <div className={styles.row}>
            <div className={styles.description}>
              <strong>{t("FIM 模型")}</strong>
              <small>{t("DeepSeek 使用 deepseek-flash；其他服务填写其 completions 模型名。")}</small>
            </div>
            <div className={styles.control}><TextInput
              value={draft.fim_model}
              placeholder="deepseek-flash"
              aria-label={t("FIM 模型")}
              onChange={(event) => onDraftChange({ ...draft, fim_model: event.target.value })}
            /></div>
          </div>
          <div className={styles.row}>
            <div className={styles.description}>
              <strong>{t("最大补全 Tokens")}</strong>
              <small>{t("单次补全的长度上限，建议 64-256。")}</small>
            </div>
            <div className={styles.control}><TextInput
              type="number"
              min={1}
              max={2048}
              step={1}
              value={draft.fim_max_tokens}
              aria-label={t("最大补全 Tokens")}
              onChange={(event) => onDraftChange({ ...draft, fim_max_tokens: Number(event.target.value) || 1 })}
            /></div>
          </div>
          <div className={styles.row}>
            <div className={styles.description}>
              <strong>{t("温度")}</strong>
              <small>{t("0-2，越低越确定。")}</small>
            </div>
            <div className={styles.control}><TextInput
              type="number"
              min={0}
              max={2}
              step={0.1}
              value={draft.fim_temperature}
              aria-label={t("温度")}
              onChange={(event) => onDraftChange({ ...draft, fim_temperature: Number(event.target.value) || 0 })}
            /></div>
          </div>
        </>}
      </> : <>
        <div className={styles.row}>
          <strong>{t("TAB 选择")}</strong>
          <span className={styles.value}>{settings ? modeLabel(settings.mode) : t("加载中…")}</span>
        </div>
        {settings?.mode === "fim" && <>
          <div className={styles.row}>
            <strong>{t("FIM 服务地址")}</strong>
            <span className={styles.value}>{settings.fim_base_url}</span>
          </div>
          <div className={styles.row}>
            <strong>{t("FIM 模型")}</strong>
            <span className={styles.value}>{settings.fim_model}</span>
          </div>
        </>}
      </>}
    </div>
  </TitledCard>;
}
