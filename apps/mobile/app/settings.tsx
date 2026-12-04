// 设置：连接电脑、外观、语音听写、桌面端可用模型与 ACP Agent。
import { useCallback, useEffect, useState } from "react";
import {
  ActivityIndicator,
  Alert,
  Pressable,
  ScrollView,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  View,
} from "react-native";
import { router } from "expo-router";
import Constants from "expo-constants";
import { connect, connected, disconnect, request } from "../lib/gateway";
import { buildPairingUrl, clearPairing, loadPairing, savePairing, type Pairing } from "../lib/pairing";
import { loadDictationEnabled, saveDictationEnabled } from "../lib/dictation";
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

type LinkState = "checking" | "online" | "offline";

export default function SettingsScreen() {
  const t = useT();
  const [pairing, setPairing] = useState<Pairing | null>(null);
  const [link, setLink] = useState<LinkState>("checking");
  const [manual, setManual] = useState(false);
  const [host, setHost] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [agents, setAgents] = useState<AcpAgent[]>([]);
  const [dictation, setDictation] = useState(true);

  const refreshAgents = useCallback(async () => {
    const [modelResult, agentResult] = await Promise.allSettled([request("models"), request("acp_agents")]);
    if (modelResult.status === "fulfilled") {
      const value = modelResult.value;
      setModels(Array.isArray(value) ? (value as ModelInfo[]) : []);
    } else {
      setModels([]);
    }
    if (agentResult.status === "fulfilled") {
      const value = agentResult.value as { agents?: AcpAgent[] } | undefined;
      setAgents(Array.isArray(value?.agents) ? value.agents : []);
    } else {
      setAgents([]);
    }
  }, []);

  useEffect(() => {
    let alive = true;
    void (async () => {
      const [stored, enabled] = await Promise.all([loadPairing(), loadDictationEnabled()]);
      if (!alive) return;
      setPairing(stored);
      setDictation(enabled);
      if (!stored) {
        setLink("offline");
        return;
      }
      try {
        if (!connected()) {
          await connect(buildPairingUrl(stored));
          await request("ping");
        }
        if (!alive) return;
        setLink("online");
        await refreshAgents();
      } catch {
        if (alive) setLink("offline");
      }
    })();
    return () => {
      alive = false;
    };
  }, [refreshAgents]);

  const connectWith = async (target: Pairing) => {
    setBusy(true);
    setError(null);
    try {
      await connect(buildPairingUrl(target));
      await request("ping");
      await savePairing(target);
      setPairing(target);
      setLink("online");
      await refreshAgents();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
      setLink("offline");
    } finally {
      setBusy(false);
    }
  };

  const connectManual = () => {
    const trimmedHost = host.trim().replace(/^wss?:\/\//i, "").replace(/\/.*$/, "");
    const trimmedToken = token.trim();
    if (!trimmedHost || !trimmedToken) {
      setError(t("请填写主机地址与配对码"));
      return;
    }
    void connectWith({ host: trimmedHost, token: trimmedToken });
  };

  const reconnect = () => {
    if (!pairing) {
      setError(t("请先扫码或手动连接这台电脑"));
      return;
    }
    void connectWith(pairing);
  };

  const unpair = async () => {
    await clearPairing();
    disconnect();
    setPairing(null);
    setLink("offline");
    setModels([]);
    setAgents([]);
  };

  const confirmUnpair = () => {
    Alert.alert(t("解除配对"), t("将忘记这台电脑，需要重新连接。"), [
      { text: t("取消"), style: "cancel" },
      { text: t("解除配对"), style: "destructive", onPress: () => void unpair() },
    ]);
  };

  const toggleDictation = (value: boolean) => {
    setDictation(value);
    void saveDictationEnabled(value);
  };

  const statusText = link === "checking" ? t("连接中…") : link === "online" ? t("已连接") : t("未连接");
  const statusColor = link === "online" ? "#3fb950" : link === "checking" ? "#d29922" : "#888";

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Pressable onPress={() => router.replace("/")} hitSlop={10}>
          <Text style={styles.back}>{t("返回")}</Text>
        </Pressable>
        <Text style={styles.title}>{t("设置")}</Text>
        <View style={styles.spacer} />
      </View>
      <ScrollView contentContainerStyle={styles.body} keyboardShouldPersistTaps="handled">
        <Text style={styles.group}>{t("连接")}</Text>
        <View style={styles.row}>
          <Text style={styles.label}>{t("电脑")}</Text>
          <Text style={styles.value}>{pairing?.host ?? t("未配对")}</Text>
        </View>
        <View style={styles.row}>
          <Text style={styles.label}>{t("状态")}</Text>
          <Text style={[styles.value, { color: statusColor }]}>{statusText}</Text>
        </View>
        <View style={styles.row}>
          <Text style={styles.label}>{t("版本")}</Text>
          <Text style={styles.value}>{Constants.expoConfig?.version ?? ""}</Text>
        </View>

        <Pressable style={[styles.action, busy && styles.disabled]} onPress={() => router.push("/scan")} disabled={busy}>
          <Text style={styles.actionText}>{t("扫码连接")}</Text>
        </Pressable>
        <Pressable style={[styles.action, styles.secondary, busy && styles.disabled]} onPress={reconnect} disabled={busy}>
          {busy ? <ActivityIndicator color="#fff" /> : <Text style={styles.actionText}>{t("重新连接")}</Text>}
        </Pressable>
        <Pressable onPress={() => setManual((value) => !value)} disabled={busy}>
          <Text style={styles.link}>{t(manual ? "收起手动输入" : "手动输入主机与配对码")}</Text>
        </Pressable>
        {manual && (
          <>
            <TextInput
              style={styles.input}
              placeholder={t("主机地址，如 192.168.43.100:13294")}
              placeholderTextColor="#666"
              autoCapitalize="none"
              autoCorrect={false}
              value={host}
              onChangeText={setHost}
            />
            <TextInput
              style={[styles.input, styles.token]}
              placeholder={t("配对码（桌面端「移动端」页可见）")}
              placeholderTextColor="#666"
              autoCapitalize="none"
              autoCorrect={false}
              value={token}
              onChangeText={setToken}
              multiline
            />
            <Pressable style={[styles.action, busy && styles.disabled]} onPress={connectManual} disabled={busy}>
              <Text style={styles.actionText}>{t("连接")}</Text>
            </Pressable>
          </>
        )}
        {error && <Text style={styles.error}>{t(error)}</Text>}
        <Pressable style={styles.unpair} onPress={confirmUnpair}>
          <Text style={styles.unpairText}>{t("解除配对")}</Text>
        </Pressable>

        <Text style={styles.group}>{t("外观")}</Text>
        <View style={styles.row}>
          <Text style={styles.label}>{t("界面语言")}</Text>
          <Text style={styles.value}>{t("跟随系统")}</Text>
        </View>

        <Text style={styles.group}>{t("语音")}</Text>
        <View style={styles.row}>
          <Text style={styles.label}>{t("听写")}</Text>
          <Switch
            value={dictation}
            onValueChange={toggleDictation}
            trackColor={{ false: "#333", true: "#2f6fed" }}
            thumbColor="#fff"
          />
        </View>
        <Text style={styles.note}>{t("当前使用系统本地语音服务。聊天输入框会显示麦克风按钮，说话内容会实时写入输入框。")}</Text>
        <Text style={styles.noteMuted}>{t("下载自定义语音模型是后续版本的功能。")}</Text>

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
    alignItems: "center",
    gap: 12,
    paddingVertical: 10,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  label: { color: "#eee", fontSize: 14, flexShrink: 1 },
  value: { color: "#888", fontSize: 13 },
  action: {
    backgroundColor: "#2f6fed",
    borderRadius: 10,
    paddingVertical: 13,
    alignItems: "center",
    marginTop: 10,
  },
  secondary: { backgroundColor: "#1e1e1e", borderWidth: 1, borderColor: "#2f6fed" },
  actionText: { color: "#fff", fontSize: 15, fontWeight: "600" },
  disabled: { opacity: 0.5 },
  link: { color: "#2f6fed", fontSize: 13, textAlign: "center", marginTop: 12 },
  input: {
    backgroundColor: "#1e1e1e",
    borderRadius: 10,
    paddingHorizontal: 14,
    paddingVertical: 12,
    color: "#fff",
    fontSize: 15,
    marginTop: 10,
  },
  token: { minHeight: 64, textAlignVertical: "top" },
  error: { color: "#ff6b6b", fontSize: 13, marginTop: 10 },
  note: { color: "#999", fontSize: 12, lineHeight: 18, marginTop: 10 },
  noteMuted: { color: "#666", fontSize: 12, lineHeight: 18, marginTop: 6 },
  empty: { color: "#666", fontSize: 12, paddingVertical: 8 },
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
