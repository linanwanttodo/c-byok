// 首页：连接向导（未配对时）-> 会话列表（左侧可折叠会话栏）。
import { useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  FlatList,
  Modal,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { router } from "expo-router";
import { connect, disconnect, request } from "../lib/gateway";
import { buildPairingUrl, clearPairing, loadPairing, savePairing, type Pairing } from "../lib/pairing";
import { createSession, deleteSession, saveSession, syncSessions, type Session, type SessionAgent } from "../lib/sessions";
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

type Phase = "checking" | "connect" | "ready";

function MenuIcon() {
  return (
    <View style={styles.menuIcon}>
      <View style={styles.menuBar} />
      <View style={styles.menuBar} />
      <View style={styles.menuBar} />
    </View>
  );
}

export default function HomeScreen() {
  const t = useT();
  const [phase, setPhase] = useState<Phase>("checking");
  const [saved, setSaved] = useState<Pairing | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manual, setManual] = useState(false);
  const [host, setHost] = useState("");
  const [token, setToken] = useState("");
  const [sessions, setSessions] = useState<Session[]>([]);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [acpAgents, setAcpAgents] = useState<AcpAgent[]>([]);
  const [picker, setPicker] = useState(false);
  const [sidebar, setSidebar] = useState(false);
  const alive = useRef(true);

  const connectWith = async (pairing: Pairing) => {
    setBusy(true);
    setError(null);
    try {
      await connect(buildPairingUrl(pairing));
      await request("ping");
      await savePairing(pairing);
      await enterHome();
    } catch (cause) {
      if (!alive.current) return;
      setError(cause instanceof Error ? cause.message : String(cause));
      setPhase("connect");
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const enterHome = useCallback(async () => {
    setPhase("ready");
    setSessions(await syncSessions());
    try {
      const models = (await request("models")) as ModelInfo[];
      setModels(Array.isArray(models) ? models : []);
    } catch {
      setModels([]);
    }
    try {
      const agents = (await request("acp_agents")) as { agents?: AcpAgent[] };
      setAcpAgents(Array.isArray(agents?.agents) ? agents.agents : []);
    } catch {
      setAcpAgents([]);
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    void (async () => {
      const stored = await loadPairing();
      if (!alive.current) return;
      setSaved(stored);
      if (!stored) {
        setPhase("connect");
        return;
      }
      try {
        await connect(buildPairingUrl(stored));
        await request("ping");
        await enterHome();
      } catch (cause) {
        if (!alive.current) return;
        setError(cause instanceof Error ? cause.message : String(cause));
        setPhase("connect");
      }
    })();
    return () => {
      alive.current = false;
    };
  }, [enterHome]);

  const startSession = async (agent: SessionAgent) => {
    const session = createSession();
    session.agent = agent;
    session.title = agent.kind === "byok" ? agent.label : agent.label;
    await saveSession(session);
    setSessions(await syncSessions());
    setPicker(false);
    router.push({ pathname: "/chat", params: { id: session.id } });
  };

  const removeSession = async (id: string) => {
    await deleteSession(id);
    setSessions(await syncSessions());
  };

  const unpair = async () => {
    await clearPairing();
    disconnect();
    setPhase("connect");
    setSaved(null);
  };

  const connectManual = () => {
    const trimmedHost = host.trim();
    const trimmedToken = token.trim();
    if (!trimmedHost || !trimmedToken) {
      setError(t("请填写主机地址与配对码"));
      return;
    }
    void connectWith({ host: trimmedHost, token: trimmedToken });
  };

  if (phase === "checking") {
    return (
      <View style={styles.centered}>
        <ActivityIndicator color="#2f6fed" />
      </View>
    );
  }

  if (phase === "connect") {
    return (
      <View style={styles.root}>
        <Text style={styles.brand}>Grok Build</Text>
        <Text style={styles.subtitle}>
          {saved ? t("上次连接 {host}", { host: saved.host }) : t("连接到电脑上的 BYOK 服务")}
        </Text>
        {saved && (
          <Pressable
            style={[styles.button, busy && styles.disabled]}
            onPress={() => void connectWith(saved)}
            disabled={busy}
          >
            {busy ? <ActivityIndicator color="#fff" /> : <Text style={styles.buttonText}>{t("重新连接")}</Text>}
          </Pressable>
        )}
        <Pressable
          style={[styles.button, styles.secondary, busy && styles.disabled]}
          onPress={() => router.push("/scan")}
          disabled={busy}
        >
          <Text style={styles.secondaryText}>{t("扫码连接")}</Text>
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
            <Pressable style={[styles.button, busy && styles.disabled]} onPress={connectManual} disabled={busy}>
              <Text style={styles.buttonText}>{t("连接")}</Text>
            </Pressable>
          </>
        )}
        {error && <Text style={styles.error}>{t(error)}</Text>}
        <Text style={styles.hint}>
          {t("在桌面端侧边栏打开「移动端」页扫码。扫一次后手机会记住这台电脑，下次自动连接。")}
        </Text>
      </View>
    );
  }

  const sidebarContent = (
    <View style={styles.sidebarInner}>
      <Text style={styles.sidebarBrand}>Grok Build</Text>
      <Pressable style={styles.newChatRow} onPress={() => { setSidebar(false); setPicker(true); }}>
        <Text style={styles.newChatText}>+ {t("新会话")}</Text>
      </Pressable>
      <ScrollView style={styles.sidebarList}>
        {sessions.map((session) => (
          <Pressable
            key={session.id}
            style={styles.sidebarItem}
            onPress={() => { setSidebar(false); router.push({ pathname: "/chat", params: { id: session.id } }); }}
            onLongPress={() => void removeSession(session.id)}
          >
            <Text style={styles.sidebarItemText} numberOfLines={1}>{session.title}</Text>
          </Pressable>
        ))}
        {sessions.length === 0 && <Text style={styles.sidebarEmpty}>{t("还没有会话")}</Text>}
      </ScrollView>
      <Pressable style={styles.sidebarItem} onPress={() => { setSidebar(false); router.push("/terminal"); }}>
        <Text style={styles.sidebarItemText}>{t("终端")}</Text>
      </Pressable>
      <Pressable style={styles.sidebarItem} onPress={() => { setSidebar(false); router.push("/settings"); }}>
        <Text style={styles.sidebarItemText}>{t("设置")}</Text>
      </Pressable>
      <Pressable style={styles.sidebarItem} onPress={() => void unpair()}>
        <Text style={styles.sidebarItemText}>{t("解除配对")}</Text>
      </Pressable>
    </View>
  );

  return (
    <View style={styles.root}>
      {sidebar && (
        <>
          <Pressable style={styles.overlay} onPress={() => setSidebar(false)} />
          <View style={styles.sidebar}>{sidebarContent}</View>
        </>
      )}
      <View style={styles.header}>
        <Pressable onPress={() => setSidebar(true)} hitSlop={10}>
          <MenuIcon />
        </Pressable>
        <Text style={styles.headerTitle}>Grok Build</Text>
        <Pressable onPress={() => setPicker(true)} hitSlop={10}>
          <Text style={styles.plus}>+</Text>
        </Pressable>
      </View>

      <FlatList
        data={sessions}
        keyExtractor={(session) => session.id}
        contentContainerStyle={styles.list}
        renderItem={({ item }) => (
          <Pressable
            style={styles.sessionRow}
            onPress={() => router.push({ pathname: "/chat", params: { id: item.id } })}
            onLongPress={() => void removeSession(item.id)}
          >
            <Text style={styles.sessionTitle} numberOfLines={1}>{item.title}</Text>
            <Text style={styles.sessionMeta} numberOfLines={1}>
              {item.agent?.label ?? t("未选择 Agent")} / {new Date(item.updatedAt).toLocaleString()}
            </Text>
          </Pressable>
        )}
        ListEmptyComponent={
          <View style={styles.empty}>
            <Text style={styles.emptyTitle}>{t("开始一个会话")}</Text>
            <Text style={styles.emptyHint}>{t("可选用本机 BYOK 模型，或连接桌面端检测到的 ACP Agent。")}</Text>
            <Pressable style={styles.button} onPress={() => setPicker(true)}>
              <Text style={styles.buttonText}>{t("新建会话")}</Text>
            </Pressable>
          </View>
        }
      />

      <Modal visible={picker} transparent animationType="slide" onRequestClose={() => setPicker(false)}>
        <Pressable style={styles.modalBackdrop} onPress={() => setPicker(false)} />
        <View style={styles.picker}>
          <Text style={styles.pickerTitle}>{t("选择会话 Agent")}</Text>
          <Text style={styles.pickerGroup}>{t("本机 BYOK 模型")}</Text>
          {models.map((model) => (
            <Pressable
              key={model.model_hash}
              style={styles.pickerRow}
              onPress={() => void startSession({ kind: "byok", model: model.model_hash, label: model.display_name })}
            >
              <Text style={styles.pickerLabel}>{model.display_name}</Text>
              <Text style={styles.pickerMeta}>{model.type ?? "openai"}</Text>
            </Pressable>
          ))}
          {models.length === 0 && <Text style={styles.pickerEmpty}>{t("桌面端还没有配置模型")}</Text>}
          <Text style={styles.pickerGroup}>ACP Agent</Text>
          {acpAgents.filter((agent) => agent.available).map((agent) => (
            <Pressable
              key={agent.id}
              style={styles.pickerRow}
              onPress={() => void startSession({ kind: "acp", id: agent.id, label: agent.label })}
            >
              <Text style={styles.pickerLabel}>{agent.label}</Text>
              <Text style={styles.pickerMeta}>{agent.source}</Text>
            </Pressable>
          ))}
          {acpAgents.length === 0 && <Text style={styles.pickerEmpty}>{t("桌面端没有检测到 ACP Agent")}</Text>}
        </View>
      </Modal>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414", padding: 20, paddingTop: 56 },
  centered: { flex: 1, backgroundColor: "#141414", alignItems: "center", justifyContent: "center" },
  brand: { color: "#fff", fontSize: 32, fontWeight: "700", textAlign: "center" },
  subtitle: { color: "#999", fontSize: 14, textAlign: "center", marginTop: 6, marginBottom: 20 },
  button: { backgroundColor: "#2f6fed", borderRadius: 10, paddingVertical: 14, alignItems: "center" },
  secondary: { backgroundColor: "#1e1e1e", borderColor: "#2f6fed", borderWidth: 1 },
  disabled: { opacity: 0.5 },
  buttonText: { color: "#fff", fontSize: 16, fontWeight: "600" },
  secondaryText: { color: "#2f6fed", fontSize: 16, fontWeight: "600" },
  link: { color: "#2f6fed", fontSize: 13, textAlign: "center" },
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
  hint: { color: "#666", fontSize: 12, textAlign: "center", lineHeight: 18, marginTop: 16 },
  header: { flexDirection: "row", alignItems: "center", justifyContent: "space-between", marginBottom: 16 },
  headerTitle: { color: "#fff", fontSize: 17, fontWeight: "600" },
  plus: { color: "#fff", fontSize: 26, lineHeight: 28 },
  menuIcon: { width: 22, gap: 4 },
  menuBar: { height: 2, borderRadius: 1, backgroundColor: "#ddd" },
  list: { paddingBottom: 24 },
  sessionRow: { paddingVertical: 12, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: "#2a2a2a" },
  sessionTitle: { color: "#fff", fontSize: 15, fontWeight: "600" },
  sessionMeta: { color: "#777", fontSize: 12, marginTop: 4 },
  empty: { paddingTop: 80, alignItems: "center", gap: 10 },
  emptyTitle: { color: "#fff", fontSize: 20, fontWeight: "700" },
  emptyHint: { color: "#888", fontSize: 13, textAlign: "center", lineHeight: 19, marginBottom: 12 },
  overlay: { ...StyleSheet.absoluteFillObject, backgroundColor: "rgba(0,0,0,0.5)", zIndex: 5 },
  sidebar: { position: "absolute", top: 0, bottom: 0, left: 0, width: 280, backgroundColor: "#1b1b1b", zIndex: 10 },
  sidebarInner: { flex: 1, padding: 18, paddingTop: 56 },
  sidebarBrand: { color: "#fff", fontSize: 18, fontWeight: "700", marginBottom: 18 },
  newChatRow: { paddingVertical: 10, borderWidth: 1, borderColor: "#333", borderRadius: 8, alignItems: "center", marginBottom: 12 },
  newChatText: { color: "#fff", fontSize: 14 },
  sidebarList: { flex: 1 },
  sidebarItem: { paddingVertical: 12, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: "#2a2a2a" },
  sidebarItemText: { color: "#ddd", fontSize: 14 },
  sidebarEmpty: { color: "#666", fontSize: 12, paddingVertical: 12 },
  modalBackdrop: { flex: 1, backgroundColor: "rgba(0,0,0,0.45)" },
  picker: { backgroundColor: "#1b1b1b", borderTopLeftRadius: 16, borderTopRightRadius: 16, padding: 20, paddingBottom: 32 },
  pickerTitle: { color: "#fff", fontSize: 17, fontWeight: "700", marginBottom: 14 },
  pickerGroup: { color: "#888", fontSize: 12, marginTop: 14, marginBottom: 6 },
  pickerRow: { flexDirection: "row", justifyContent: "space-between", paddingVertical: 11, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: "#2a2a2a" },
  pickerLabel: { color: "#fff", fontSize: 14 },
  pickerMeta: { color: "#777", fontSize: 12 },
  pickerEmpty: { color: "#666", fontSize: 12, paddingVertical: 8 },
});
