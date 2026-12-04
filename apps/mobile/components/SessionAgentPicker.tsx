// 新建会话 / 切换 Agent：BYOK 模型或 ACP Agent（ACP 先选工作目录）。
import { useEffect, useState } from "react";
import {
  ActivityIndicator,
  Modal,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
} from "react-native";
import { fetchAgents, type AcpAgent, type ModelInfo } from "../lib/agents";
import { agentBadge, type SessionAgent } from "../lib/sessions";
import { useT } from "../lib/i18n";
import DirectoryBrowser from "./DirectoryBrowser";

interface Props {
  visible: boolean;
  current?: SessionAgent | null;
  onClose: () => void;
  onSelect: (agent: SessionAgent) => void;
}

function sameAgent(left: SessionAgent | null | undefined, right: SessionAgent | null | undefined): boolean {
  if (!left || !right || left.kind !== right.kind) return false;
  if (left.kind === "byok" && right.kind === "byok") return left.model === right.model;
  if (left.kind === "acp" && right.kind === "acp") return left.id === right.id;
  return false;
}

export default function SessionAgentPicker({ visible, current, onClose, onSelect }: Props) {
  const t = useT();
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [agents, setAgents] = useState<AcpAgent[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pendingAcp, setPendingAcp] = useState<AcpAgent | null>(null);

  useEffect(() => {
    if (!visible) {
      setPendingAcp(null);
      return;
    }
    let alive = true;
    setLoading(true);
    setError(null);
    void fetchAgents()
      .then((catalog) => {
        if (!alive) return;
        setModels(catalog.models);
        setAgents(catalog.agents);
      })
      .catch((cause) => {
        if (!alive) return;
        setError(cause instanceof Error ? cause.message : String(cause));
        setModels([]);
        setAgents([]);
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [visible]);

  const chooseAcp = (agent: AcpAgent) => {
    setPendingAcp(agent);
  };

  return (
    <Modal visible={visible} transparent animationType="slide" onRequestClose={pendingAcp ? () => setPendingAcp(null) : onClose}>
      <Pressable style={styles.backdrop} onPress={pendingAcp ? () => setPendingAcp(null) : onClose} />
      <View style={styles.sheet}>
        {pendingAcp ? (
          <DirectoryBrowser
            agentLabel={pendingAcp.label}
            onBack={() => setPendingAcp(null)}
            onSelect={(path) => {
              const agent = pendingAcp;
              setPendingAcp(null);
              onSelect({ kind: "acp", id: agent.id, label: agent.label, cwd: path });
            }}
          />
        ) : (
          <>
            <View style={styles.header}>
              <Text style={styles.title}>{t("选择会话 Agent")}</Text>
              <Pressable onPress={onClose} hitSlop={8}>
                <Text style={styles.cancel}>{t("取消")}</Text>
              </Pressable>
            </View>
            {loading ? (
              <View style={styles.loading}>
                <ActivityIndicator color="#2f6fed" />
              </View>
            ) : (
              <ScrollView style={styles.list} keyboardShouldPersistTaps="handled">
                {error && <Text style={styles.error}>{t(error)}</Text>}
                <Text style={styles.group}>{t("本机 BYOK 模型")}</Text>
                {models.map((model) => {
                  const badge = agentBadge({ kind: "byok", model: model.model_hash, label: model.display_name });
                  const selected = sameAgent(current, { kind: "byok", model: model.model_hash, label: model.display_name });
                  return (
                    <Pressable
                      key={model.model_hash}
                      style={styles.row}
                      onPress={() => onSelect({ kind: "byok", model: model.model_hash, label: model.display_name })}
                    >
                      <View style={[styles.badge, { backgroundColor: badge.color }]}>
                        <Text style={styles.badgeText}>{badge.text}</Text>
                      </View>
                      <View style={styles.rowBody}>
                        <Text style={styles.label}>{model.display_name}</Text>
                        <Text style={styles.meta}>{model.type ?? "openai"}</Text>
                      </View>
                      {selected && <Text style={styles.current}>{t("当前")}</Text>}
                    </Pressable>
                  );
                })}
                {models.length === 0 && <Text style={styles.empty}>{t("桌面端还没有配置模型")}</Text>}

                <Text style={styles.group}>ACP Agent</Text>
                {agents.filter((agent) => agent.available).map((agent) => {
                  const badge = agentBadge({ kind: "acp", id: agent.id, label: agent.label });
                  const selected = sameAgent(current, { kind: "acp", id: agent.id, label: agent.label });
                  return (
                    <Pressable key={agent.id} style={styles.row} onPress={() => chooseAcp(agent)}>
                      <View style={[styles.badge, { backgroundColor: badge.color }]}>
                        <Text style={styles.badgeText}>{badge.text}</Text>
                      </View>
                      <View style={styles.rowBody}>
                        <Text style={styles.label}>{agent.label}</Text>
                        <Text style={styles.meta}>{agent.source}</Text>
                      </View>
                      {selected && <Text style={styles.current}>{t("当前")}</Text>}
                    </Pressable>
                  );
                })}
                {agents.filter((agent) => agent.available).length === 0 && (
                  <Text style={styles.empty}>{t("桌面端没有检测到 ACP Agent")}</Text>
                )}
                <Text style={styles.hint}>{t("ACP Agent 需要先选择桌面工作目录；一个会话只能绑定一个 Agent。")}</Text>
              </ScrollView>
            )}
          </>
        )}
      </View>
    </Modal>
  );
}

const styles = StyleSheet.create({
  backdrop: { flex: 1, backgroundColor: "rgba(0,0,0,0.45)" },
  sheet: {
    backgroundColor: "#1b1b1b",
    borderTopLeftRadius: 16,
    borderTopRightRadius: 16,
    padding: 20,
    paddingBottom: 28,
    maxHeight: "85%",
  },
  header: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", marginBottom: 10 },
  title: { color: "#fff", fontSize: 17, fontWeight: "700" },
  cancel: { color: "#2f6fed", fontSize: 14 },
  loading: { paddingVertical: 36, alignItems: "center" },
  list: { flexShrink: 1, marginTop: 4, maxHeight: 480 },
  error: { color: "#ff6b6b", fontSize: 12, marginBottom: 8, lineHeight: 17 },
  group: { color: "#888", fontSize: 12, marginTop: 14, marginBottom: 4 },
  row: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingVertical: 10,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  badge: { width: 30, height: 30, borderRadius: 8, alignItems: "center", justifyContent: "center" },
  badgeText: { color: "#fff", fontSize: 10, fontWeight: "700" },
  rowBody: { flex: 1, minWidth: 0 },
  label: { color: "#fff", fontSize: 14 },
  meta: { color: "#777", fontSize: 11, marginTop: 2 },
  current: { color: "#2f6fed", fontSize: 12 },
  empty: { color: "#666", fontSize: 12, paddingVertical: 8 },
  hint: { color: "#666", fontSize: 11, lineHeight: 17, marginTop: 16 },
});
