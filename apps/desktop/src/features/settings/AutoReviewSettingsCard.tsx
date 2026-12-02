import { useCallback, useEffect, useMemo, useState } from "react";
import { api, pluginText, type AutoReviewSettingsView } from "../../shared/api";
import { useI18n } from "../../i18n/store";
import { useAppStore } from "../../shared/store/appStore";
import { Button } from "../../shared/ui/Button";
import { Checkbox } from "../../shared/ui/Checkbox";
import { ModelSelect, type ModelSelectOption } from "../../shared/ui/ModelSelect";
import { claudeIcon, flatColorOrganizationIcon, openAiIcon } from "../../shared/ui/icons";
import { TitledCard } from "../../shared/ui/TitledCard";
import { useMessage } from "../../shared/ui/message";
import { modelProviderName } from "../../shared/utils/modelProvider";
import styles from "./CommitSettingsCard.module.scss";

function errorText(cause: unknown) {
  return cause instanceof Error ? cause.message : String(cause);
}

export function AutoReviewSettingsCard() {
  const { models, plugins } = useAppStore();
  const { locale } = useI18n();
  const message = useMessage();
  const [view, setView] = useState<AutoReviewSettingsView | null>(null);
  const [modelDraft, setModelDraft] = useState("");
  const [editing, setEditing] = useState(false);
  const [savingModel, setSavingModel] = useState(false);

  useEffect(() => {
    let active = true;
    void api.autoReviewSettings().then((loaded) => {
      if (active) {
        setView(loaded);
        setModelDraft(loaded.model_id);
      }
    }).catch((cause) => {
      if (active) message(errorText(cause));
    });
    return () => {
      active = false;
    };
  }, [message]);

  const modelOptions = useMemo(() => {
    const options: ModelSelectOption[] = [];
    const seen = new Set<string>();
    for (const model of models) {
      seen.add(model.model_hash);
      options.push({
        value: model.model_hash,
        label: model.display_name && model.display_name !== model.model_id
          ? `${model.display_name}（${model.model_id}）`
          : model.display_name || model.model_id,
        group: modelProviderName(model),
        icon: model.type === "anthropic" ? claudeIcon : openAiIcon,
      });
    }
    for (const plugin of plugins) {
      for (const provider of plugin.providers) {
        if (!provider.configured) continue;
        const group = pluginText(provider.displayName, locale) || plugin.name;
        for (const model of provider.models.filter((model) => model.enabled)) {
          seen.add(model.id);
          options.push({
            value: model.id,
            label: model.displayName,
            group,
            iconSrc: model.icon || undefined,
            icon: model.icon ? undefined : flatColorOrganizationIcon,
          });
        }
      }
    }
    if (view?.model_id && !seen.has(view.model_id)) {
      options.push({ value: view.model_id, label: view.model_id, group: "Cursor" });
    }
    return options;
  }, [locale, models, plugins, view]);

  const persist = useCallback(
    async (settings: AutoReviewSettingsView) => {
      const saved = await api.setAutoReviewSettings({
        enabled: settings.enabled,
        review_shell: settings.review_shell,
        review_web: settings.review_web,
        review_mcp: settings.review_mcp,
        model_id: modelDraft.trim(),
      });
      setView(saved);
      setModelDraft(saved.model_id);
      return saved;
    },
    [modelDraft],
  );

  const toggleEnabled = useCallback(
    async (enabled: boolean) => {
      if (!view) return;
      try {
        await persist({ ...view, enabled });
      } catch (cause) {
        message(errorText(cause));
      }
    },
    [view, persist, message],
  );

  const toggleCategory = useCallback(
    async (category: "review_shell" | "review_web" | "review_mcp", checked: boolean) => {
      if (!view) return;
      try {
        await persist({ ...view, [category]: checked });
      } catch (cause) {
        message(errorText(cause));
      }
    },
    [view, persist, message],
  );

  const editModel = useCallback(() => {
    setModelDraft(view?.model_id ?? "");
    setEditing(true);
  }, [view]);

  const cancelModelEdit = useCallback(() => {
    setModelDraft(view?.model_id ?? "");
    setEditing(false);
  }, [view]);

  const saveModel = useCallback(async () => {
    if (!view) return;
    setSavingModel(true);
    try {
      await persist(view);
      setEditing(false);
    } catch (cause) {
      message(errorText(cause));
    } finally {
      setSavingModel(false);
    }
  }, [view, persist, message]);

  const selectedModelLabel = modelOptions.find((option) => option.value === view?.model_id)?.label
    ?? view?.model_id
    ?? t("跟随当前运行的模型");
  const action = editing ? (
    <div className={styles.actionGroup}>
      <Button size="small" disabled={savingModel} onClick={cancelModelEdit}>{t("取消")}</Button>
      <Button variant="primary" size="small" disabled={savingModel} onClick={() => void saveModel()}>
        {savingModel ? t("保存中…") : t("保存")}
      </Button>
    </div>
  ) : (
    <button type="button" className={styles.textButton} disabled={!view} onClick={editModel}>
      {t("编辑")}
    </button>
  );

  return (
    <TitledCard title={t("Auto-review 审查设置")} action={action}>
      <div className={styles.content}>
        <div className={styles.row}>
          <div className={styles.details}>
            <strong>{t("启用 Auto-review")}</strong>
            <small>{t("在 Cursor 的 Auto-review 模式下，由审查模型先判断 Shell、网页抓取和 MCP 调用能否自动执行；未通过时展示 Cursor 原生审批卡片。")}</small>
          </div>
          <Checkbox
            label={t("启用 Auto-review")}
            disabled={!view}
            checked={view?.enabled ?? false}
            onChange={(checked) => void toggleEnabled(checked)}
          />
        </div>
        <div className={styles.row}>
          <div className={styles.details}>
            <strong>{t("审查范围")}</strong>
          </div>
          <div className={styles.actionGroup}>
            <Checkbox
              label={t("Shell 命令")}
              disabled={!view?.enabled}
              checked={view?.review_shell ?? true}
              onChange={(checked) => void toggleCategory("review_shell", checked)}
            />
            <Checkbox
              label={t("网页抓取")}
              disabled={!view?.enabled}
              checked={view?.review_web ?? true}
              onChange={(checked) => void toggleCategory("review_web", checked)}
            />
            <Checkbox
              label={t("MCP 调用")}
              disabled={!view?.enabled}
              checked={view?.review_mcp ?? true}
              onChange={(checked) => void toggleCategory("review_mcp", checked)}
            />
          </div>
        </div>
        <div className={styles.row}>
          <div className={styles.details}>
            <strong>{t("审查模型")}</strong>
            <small>{view && !view.model_configured ? t("所选模型已不存在，审查会失败并回退到审批卡片。") : t("留空时使用当前对话正在运行的模型进行审查。")}</small>
          </div>
          {editing ? <div className={styles.select}>
            <ModelSelect
              mode="single"
              value={modelDraft}
              options={modelOptions}
              disabled={savingModel}
              label={t("审查模型")}
              onChange={setModelDraft}
            />
          </div> : <span className={styles.value}>{selectedModelLabel}</span>}
        </div>
      </div>
    </TitledCard>
  );
}
