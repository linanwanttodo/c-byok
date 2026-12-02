import { useCallback, useEffect, useState } from "react";
import { api, type AliasTargetView, type AliasView, type Model } from "../../shared/api";
import { PageContent } from "../../shell/layout/PageContent";
import { Button } from "../../shared/ui/Button";
import { ConfirmDialog } from "../../shared/ui/ConfirmDialog";
import { FormField, TextInput } from "../../shared/ui/FormControls";
import { Modal } from "../../shared/ui/Modal";
import { Select } from "../../shared/ui/Select";
import { Switch } from "../../shared/ui/Switch";
import { TitledCard } from "../../shared/ui/TitledCard";
import { Icon } from "../../shared/ui/Icon";
import { addIcon, chevronDownIcon, editIcon, trashIcon } from "../../shared/ui/icons";
import controls from "../../shared/ui/Controls.module.scss";
import styles from "./Aliases.module.scss";
import { useMessage } from "../../shared/ui/message";
import { PageActions } from "../../shell/PageActions";

interface AliasDraft {
  id: string | null;
  name: string;
  description: string;
  enabled: boolean;
  targets: string[];
}

type Status = "working" | "partial" | "unavailable" | "disabled";

function statusOf(view: AliasView): Status {
  if (!view.enabled) return "disabled";
  if (!view.targets.length) return "unavailable";
  return view.targets.some((target) => target.available)
    ? view.targets.every((target) => target.available) ? "working" : "partial"
    : "unavailable";
}

function emptyDraft(): AliasDraft {
  return { id: null, name: "", description: "", enabled: true, targets: [] };
}

function draftOf(view: AliasView): AliasDraft {
  return {
    id: view.id,
    name: view.name,
    description: view.description,
    enabled: view.enabled,
    targets: view.target_hashes,
  };
}

export function AliasesPage() {
  const { models } = useModels();
  const message = useMessage();
  const [aliases, setAliases] = useState<AliasView[] | null>(null);
  const [draft, setDraft] = useState<AliasDraft | null>(null);
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState<AliasView | null>(null);

  const refresh = useCallback(() => {
    const report = (cause: unknown) => message(cause instanceof Error ? cause.message : String(cause));
    void api.aliases().then(setAliases).catch(report);
  }, [message]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const save = async () => {
    if (!draft) return;
    setSaving(true);
    try {
      const input = {
        name: draft.name,
        description: draft.description,
        enabled: draft.enabled,
        targets: draft.targets,
      };
      if (draft.id) await api.updateAlias(draft.id, input);
      else await api.createAlias(input);
      setDraft(null);
      refresh();
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setSaving(false);
    }
  };

  const move = (index: number, step: number) => {
    if (!draft) return;
    const next = [...draft.targets];
    const target = index + step;
    if (target < 0 || target >= next.length) return;
    [next[index], next[target]] = [next[target], next[index]];
    setDraft({ ...draft, targets: next });
  };

  const confirmDelete = async () => {
    if (!deleting) return;
    try {
      await api.deleteAlias(deleting.id);
      setDeleting(null);
      refresh();
    } catch (cause) {
      message(cause instanceof Error ? cause.message : String(cause));
    }
  };

  const statusLabels: Record<Status, string> = {
    working: t("正常"),
    partial: t("部分可用"),
    unavailable: t("不可用"),
    disabled: t("已停用"),
  };

  const modelOptions = models.map((model: Model) => ({
    value: model.model_hash,
    label: `${model.display_name} (${model.model_id})`,
  }));
  const targetLabel = (hash: string) => {
    const model = models.find((candidate: Model) => candidate.model_hash === hash);
    return model ? model.display_name : hash;
  };

  const content = (
    <div className={styles.page}>
      <PageActions>
        <Button variant="primary" onClick={() => setDraft(emptyDraft())}>
          {t("新建路由组")}
        </Button>
      </PageActions>
      <TitledCard title={t("模型路由组")}>
        <div className={styles.aliasList}>
          {(aliases ?? []).map((view) => {
            const status = statusOf(view);
            return (
              <div className={styles.aliasRow} key={view.id}>
                <div className={styles.aliasInfo}>
                  <div className={styles.aliasNameRow}>
                    <strong>{view.name}</strong>
                    <span className={styles.aliasStatus} data-status={status}>
                      {statusLabels[status]}
                    </span>
                  </div>
                  {view.description && (
                    <small>{view.description}</small>
                  )}
                  <small>
                    {view.target_hashes.map((hash, index) => (
                      <span key={hash}>
                        {index > 0 && " → "}
                        {targetLabel(hash)}
                        {!view.targets.find((target: AliasTargetView) => target.model_hash === hash)?.available && t("（缺失）")}
                      </span>
                    ))}
                  </small>
                </div>
                <div className={styles.aliasActions}>
                  <button className={controls.iconButton} aria-label={t("编辑")} onClick={() => setDraft(draftOf(view))}>
                    <Icon icon={editIcon} size="1.1em" />
                  </button>
                  <button className={controls.iconButton} aria-label={t("删除")} onClick={() => setDeleting(view)}>
                    <Icon icon={trashIcon} size="1.1em" />
                  </button>
                </div>
              </div>
            );
          })}
          {aliases && aliases.length === 0 && <div className={styles.aliasEmpty}>{t("还没有路由组。路由组是一个稳定的模型名称，包含多个已配置的模型成员；按顺序尝试成员，首个可用且成功的成员生效。")}</div>}
        </div>
      </TitledCard>

      <Modal
        open={draft !== null}
        title={draft?.id ? t("编辑路由组") : t("新建路由组")}
        busy={saving}
        wide
        onClose={() => setDraft(null)}
        onSubmit={() => void save()}
        submitDisabled={saving || !draft?.name.trim()}
      >
        {draft && <>
          <FormField label={t("名称")} hint={t("仅限小写字母、数字、点、下划线和连字符；Cursor 中直接选择该名称即可使用。")}>
            <TextInput value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} />
          </FormField>
          <FormField label={t("备注")}>
            <TextInput value={draft.description} onChange={(event) => setDraft({ ...draft, description: event.target.value })} />
          </FormField>
          <div className={styles.aliasEnabledRow}>
            <span>{t("启用")}</span>
            <Switch checked={draft.enabled} label={t("启用")} onChange={(enabled) => setDraft({ ...draft, enabled })} />
          </div>
          <FormField label={t("成员模型（按优先级排序）")} hint={t("请求先走第一个可用目标；上游失败时在输出前自动切换到下一个目标。")}>
            <div className={styles.aliasTargets}>
              {draft.targets.map((hash, index) => (
                <div className={styles.aliasTargetRow} key={`${hash}-${index}`}>
                  <Select
                    value={hash}
                    options={modelOptions}
                    ariaLabel={t("成员模型")}
                    onChange={(value) => {
                      const targets = [...draft.targets];
                      targets[index] = value;
                      setDraft({ ...draft, targets });
                    }}
                  />
                  <div className={styles.aliasTargetControls}>
                    <button className={controls.iconButton} aria-label={t("上移")} disabled={index === 0} onClick={() => move(index, -1)}>
                      <Icon icon={chevronDownIcon} size="1.1em" className={styles.chevronUp} />
                    </button>
                    <button className={controls.iconButton} aria-label={t("下移")} disabled={index === draft.targets.length - 1} onClick={() => move(index, 1)}>
                      <Icon icon={chevronDownIcon} size="1.1em" />
                    </button>
                    <button className={controls.iconButton} aria-label={t("移除")} onClick={() => setDraft({ ...draft, targets: draft.targets.filter((_, current) => current !== index) })}>
                      <Icon icon={trashIcon} size="1.1em" />
                    </button>
                  </div>
                </div>
              ))}
              <Button onClick={() => {
                const first = modelOptions[0]?.value;
                if (!first) return;
                setDraft({ ...draft, targets: [...draft.targets, first] });
              }}>
                <Icon icon={addIcon} size="1.1em" />
                {t("添加成员")}
              </Button>
            </div>
          </FormField>
        </>}
      </Modal>

      <ConfirmDialog
        open={deleting !== null}
        title={t("删除路由组")}
        onCancel={() => setDeleting(null)}
        onConfirm={() => void confirmDelete()}
      >
        {deleting && <p>{t("删除路由组 {name}？删除后 Cursor 中该名称将不再可用。", { name: deleting.name })}</p>}
      </ConfirmDialog>
    </div>
  );
  return <PageContent title={t("模型路由组")} sections={[{ key: "aliases", estimatedHeight: 400, content }]} />;
}

function useModels() {
  const [models, setModels] = useState<Model[]>([]);
  useEffect(() => {
    void api.models().then(setModels).catch(() => undefined);
  }, []);
  return { models };
}

