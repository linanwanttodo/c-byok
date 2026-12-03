// 设置：连接信息、桌面端可用模型与 ACP Agent、解除配对。
import { useEffect, useState } from "react";
import { Pressable, ScrollView, StyleSheet, Text, View } from "react-native";
import { router } from "expo-router";
import { disconnect, request } from "../lib/gateway";
import { clearPairing, loadPairing } from "../lib/pairing";
import { useT } from "../lib/i18n";

interface ModelInfo {
  model_hash: string;
  display_name: string;
  type?: string;
}

interface AcpAgent {
  id: string;
  label: string;
  source: string;
  available: boolean;
}

export default function SettingsScreen() {
  const t = useT();
  const [host, setHost] = useState<string | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [agents, setAgents] = useState<AcpAgent[]>([]);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void (async () => {
      const pairing = await loadPairing();
      setHost(pairing?.host ?? null);
      try {
        const value = (await request("models")) as ModelInfo[];
        setModels(Array.isArray(value) ? value : []);
      } catch (cause) {
        setError(cause instanceof Error ? cause.message : String(cause));
      }
      try {
        const value = (await request("acp_agents")) as { agents?: AcpAgent[] };
        setAgents(Array.isArray(value?.agents) ? value.agents : []);
      } catch {
        setAgents([]);
      }
    })();
  }, []);

  const unpair = async () => {
    await clearPairing();
    disconnect();
    router.replace("/");
  };

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Pressable onPress={() => router.replace("/")} hitSlop={10}>
          <Text style={styles.back}>{t("返回")}</Text>
        </Pressable>
        <Text style={styles.title}>{t("设置")}</Text>
        <View style={styles.spacer} />
      </View>
      <ScrollView contentContainerStyle={styles.body}>
        <Text style={styles.group}>{t("连接")}</Text>
        <View style={styles.row}>
          <Text style={styles.label}>{t("电脑")}</Text>
          <Text style={styles.value}>{host ?? t("未配对")}</Text>
        </View>
        <View style={styles.row}>
          <Text style={styles.label}>{t("界面语言")}</Text>
          <Text style={styles.value}>{t("跟随系统")}</Text>
        </View>

        <Text style={styles.group}>{t("本机 BYOK 模型")}</Text>
        {models.map((model) => (
          <View style={styles.row} key={model.model_hash}>
            <Text style={styles.label}>{model.display_name}</Text>
            <Text style={styles.value}>{model.type ?? "openai"}</Text>
          </View>
        ))}
        {models.length === 0 && <Text style={styles.empty}>{t("桌面端还没有配置模型")}</Text>}

        <Text style={styles.group}>ACP Agent</Text>
        {agents.map((agent) => (
          <View style={styles.row} key={agent.id}>
            <Text style={styles.label}>{agent.label}</Text>
            <Text style={styles.value}>
              {agent.source} {agent.available ? "" : t("不可用")}
            </Text>
          </View>
        ))}
        {agents.length === 0 && <Text style={styles.empty}>{t("桌面端没有检测到 ACP Agent")}</Text>}

        {error && <Text style={styles.error}>{t(error)}</Text>}
        <Pressable style={styles.unpair} onPress={() => void unpair()}>
          <Text style={styles.unpairText}>{t("解除配对")}</Text>
        </Pressable>
      </ScrollView>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414" },
  header: {
    flexDirection: "row",
    alignItems: "center",
    paddingHorizontal: 16,
    paddingTop: 52,
    paddingBottom: 12,
  },
  back: { color: "#2f6fed", fontSize: 15, width: 44 },
  title: { flex: 1, color: "#fff", fontSize: 16, fontWeight: "600", textAlign: "center" },
  spacer: { width: 44 },
  body: { padding: 16, paddingBottom: 40 },
  group: { color: "#888", fontSize: 12, marginTop: 20, marginBottom: 6 },
  row: {
    flexDirection: "row",
    justifyContent: "space-between",
    gap: 12,
    paddingVertical: 10,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  label: { color: "#eee", fontSize: 14, flexShrink: 1 },
  value: { color: "#888", fontSize: 13 },
  empty: { color: "#666", fontSize: 12, paddingVertical: 8 },
  error: { color: "#ff6b6b", fontSize: 12, marginTop: 12 },
  unpair: {
    marginTop: 28,
    borderWidth: 1,
    borderColor: "#a33",
    borderRadius: 10,
    paddingVertical: 13,
    alignItems: "center",
  },
  unpairText: { color: "#ff6b6b", fontSize: 15, fontWeight: "600" },
});
