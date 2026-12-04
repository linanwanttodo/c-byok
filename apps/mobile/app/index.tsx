// 首页：按 Agent 分组的会话列表。连接在设置页完成，未连接时以空态引导。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ActivityIndicator,
  Alert,
  Image,
  Pressable,
  SectionList,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { router, useFocusEffect, useLocalSearchParams } from "expo-router";
import { connect, connected, grokSessions, request, type GrokSessionInfo } from "../lib/gateway";
import { buildPairingUrl, loadPairing } from "../lib/pairing";
import {
  createSessionForAgent,
  deleteSession,
  groupSessions,
  sessionBadge,
  syncSessions,
  type RemoteSessionGroup,
  type Session,
  type SessionAgent,
  type SessionSync,
} from "../lib/sessions";
import { useT } from "../lib/i18n";
import SessionAgentPicker from "../components/SessionAgentPicker";

const GROUP_PREVIEW = 3;

function SearchIcon() {
  return (
    <View style={styles.searchIcon}>
      <View style={styles.searchRing} />
      <View style={styles.searchHandle} />
    </View>
  );
}

export default function HomeScreen() {
  const t = useT();
  const params = useLocalSearchParams<{ new?: string }>();
  const [sessions, setSessions] = useState<Session[]>([]);
  const [serverGroups, setServerGroups] = useState<RemoteSessionGroup[]>([]);
  const [picker, setPicker] = useState(false);
  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState("");
  const [draft, setDraft] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [connectedNow, setConnectedNow] = useState(false);
  const [syncing, setSyncing] = useState(true);
  const [liveSessions, setLiveSessions] = useState<GrokSessionInfo[]>([]);
  const [liveError, setLiveError] = useState<string | null>(null);
  const [liveLoaded, setLiveLoaded] = useState(false);
  const alive = useRef(true);
  const liveBusy = useRef(false);

  const applySync = useCallback((sync: SessionSync) => {
    setSessions(sync.sessions);
    setServerGroups(sync.groups);
  }, []);

  const refresh = useCallback(async () => {
    setSyncing(true);
    applySync(await syncSessions());
    const pairing = await loadPairing();
    if (!pairing) {
      if (alive.current) {
        setConnectedNow(false);
        setSyncing(false);
      }
      return;
    }
    try {
      if (!connected()) {
        await connect(buildPairingUrl(pairing));
        await request("ping");
      }
      if (!alive.current) return;
      setConnectedNow(true);
      applySync(await syncSessions());
    } catch {
      if (alive.current) setConnectedNow(false);
    } finally {
      if (alive.current) setSyncing(false);
    }
  }, [applySync]);

  useFocusEffect(
    useCallback(() => {
      alive.current = true;
      void refresh();
      return () => {
        alive.current = false;
      };
    }, [refresh]),
  );

  useEffect(() => {
    if (params.new === "1" && connectedNow) setPicker(true);
  }, [params.new, connectedNow]);

  useFocusEffect(
    useCallback(() => {
      if (!connectedNow) {
        setLiveSessions([]);
        setLiveError(null);
        setLiveLoaded(false);
        return;
      }
      let mounted = true;
      setLiveLoaded(false);
      liveBusy.current = false;
      const load = async () => {
        if (liveBusy.current) return;
        liveBusy.current = true;
        try {
          const sessions = await grokSessions();
          if (mounted) {
            setLiveSessions(sessions);
            setLiveError(null);
          }
        } catch (cause) {
          if (mounted) {
            setLiveSessions([]);
            setLiveError(cause instanceof Error ? cause.message : String(cause));
          }
        } finally {
          liveBusy.current = false;
          if (mounted) setLiveLoaded(true);
        }
      };
      void load();
      const timer = setInterval(() => void load(), 5000);
      return () => {
        mounted = false;
        liveBusy.current = false;
        clearInterval(timer);
      };
    }, [connectedNow]),
  );

  const startSession = async (agent: SessionAgent) => {
    const initial = draft.trim();
    const session = await createSessionForAgent(agent);
    setDraft("");
    applySync(await syncSessions());
    setPicker(false);
    router.push({
      pathname: "/chat",
      params: initial ? { id: session.id, initial } : { id: session.id },
    });
  };

  const removeSession = async (id: string) => {
    await deleteSession(id);
    applySync(await syncSessions());
  };

  const confirmRemove = (session: Session) => {
    Alert.alert(t("删除会话"), session.title, [
      { text: t("取消"), style: "cancel" },
      { text: t("删除"), style: "destructive", onPress: () => void removeSession(session.id) },
    ]);
  };

  const openPicker = () => {
    if (!connectedNow) {
      router.push("/settings");
      return;
    }
    setPicker(true);
  };

  const recentCutoff = Date.now() - 3 * 24 * 60 * 60 * 1000;
  const visibleSessions = showAll
    ? sessions
    : sessions.filter((session) => session.updatedAt >= recentCutoff);
  const needle = query.trim().toLowerCase();
  const matchedSessions = needle
    ? sessions.filter((session) => session.title.toLowerCase().includes(needle))
    : visibleSessions;

  const sections = useMemo(
    () => groupSessions(matchedSessions, serverGroups).map((group) => ({
      ...group,
      total: group.sessions.length,
      data: expanded[group.key] ? group.sessions : group.sessions.slice(0, GROUP_PREVIEW),
    })),
    [matchedSessions, serverGroups, expanded],
  );

  const toggleGroup = (key: string) => {
    setExpanded((current) => ({ ...current, [key]: !current[key] }));
  };

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Pressable style={styles.avatar} onPress={() => router.push("/settings")}>
          <Image source={require("../assets/icon.png")} style={styles.avatarImage} />
        </Pressable>
        <View style={styles.headerTitles}>
          <Text style={styles.headerTitle}>Agent Control</Text>
          <Text style={styles.headerMeta}>
            {connectedNow ? t("远程") : t("未连接")}
          </Text>
        </View>
        <Pressable onPress={() => setSearching((value) => !value)} hitSlop={12}>
          <SearchIcon />
        </Pressable>
        <Pressable onPress={openPicker} hitSlop={12}>
          <Text style={styles.plus}>+</Text>
        </Pressable>
      </View>

      {searching && (
        <TextInput
          style={styles.searchInput}
          value={query}
          onChangeText={setQuery}
          placeholder={t("搜索会话")}
          placeholderTextColor="#666"
          autoFocus
        />
      )}

      <SectionList
        style={styles.listBody}
        sections={sections}
        keyExtractor={(session) => session.id}
        stickySectionHeadersEnabled={false}
        contentContainerStyle={styles.list}
        ListHeaderComponent={connectedNow ? (
          <View style={styles.liveSection}>
            <View style={styles.groupHeader}>
              <View style={[styles.badge, styles.liveBadge]}>
                <View style={styles.liveDot} />
              </View>
              <Text style={styles.groupLabel} numberOfLines={1}>Agent Control · {t("桌面实时")}</Text>
              <Text style={styles.groupCount}>{liveSessions.length}</Text>
            </View>
            {liveError ? <Text style={styles.liveError}>{liveError}</Text> : null}
            {!liveLoaded && !liveError ? (
              <ActivityIndicator color="#2f6fed" style={styles.liveLoading} />
            ) : null}
            {liveLoaded && !liveError && liveSessions.length === 0 ? (
              <Text style={styles.liveEmpty}>{t("暂无活跃的桌面实时会话")}</Text>
            ) : null}
            {liveSessions.map((item) => (
              <Pressable
                key={item.conversationId}
                style={styles.liveRow}
                onPress={() => router.push({
                  pathname: "/live",
                  params: {
                    conversationId: item.conversationId,
                    title: item.title || item.conversationId.slice(0, 8),
                  },
                })}
              >
                <View style={styles.liveRowDot} />
                <View style={styles.sessionText}>
                  <Text style={styles.liveTitle} numberOfLines={1}>
                    {item.title || item.conversationId.slice(0, 8)}
                  </Text>
                  <Text style={styles.liveMeta} numberOfLines={1}>
                    {t("最近活动")} · {new Date(item.lastActivityMs).toLocaleString()}
                  </Text>
                </View>
              </Pressable>
            ))}
          </View>
        ) : null}
        renderSectionHeader={({ section }) => {
          const canExpand = section.total > GROUP_PREVIEW;
          const isExpanded = Boolean(expanded[section.key]);
          return (
            <Pressable
              style={styles.groupHeader}
              onPress={() => canExpand && toggleGroup(section.key)}
              disabled={!canExpand}
            >
              <View style={[styles.badge, styles.groupBadge, { backgroundColor: section.badge.color }]}>
                <Text style={styles.badgeText}>{section.badge.text}</Text>
              </View>
              <Text style={styles.groupLabel} numberOfLines={1}>
                {section.label || t("未选择 Agent")}
              </Text>
              {section.category ? <Text style={styles.groupCategory}>{section.category}</Text> : null}
              <Text style={styles.groupCount}>{section.total}</Text>
              {canExpand && (
                <Text style={styles.groupAction}>{isExpanded ? t("收起") : t("展开")}</Text>
              )}
            </Pressable>
          );
        }}
        renderItem={({ item }) => {
          const badge = sessionBadge(item);
          return (
            <Pressable
              style={styles.sessionRow}
              onPress={() => router.push({ pathname: "/chat", params: { id: item.id } })}
              onLongPress={item.readOnly ? undefined : () => confirmRemove(item)}
            >
              <View style={[styles.badge, { backgroundColor: badge.color }]}>
                <Text style={styles.badgeText}>{badge.text}</Text>
              </View>
              <View style={styles.sessionText}>
                <Text style={styles.sessionTitle} numberOfLines={1}>{item.title}</Text>
                <Text style={styles.sessionMeta} numberOfLines={1}>
                  {item.agent?.label ?? item.remoteAgent?.label ?? t("未选择 Agent")} / {new Date(item.updatedAt).toLocaleString()}
                  {item.readOnly ? ` / ${t("只读")}` : ""}
                </Text>
              </View>
            </Pressable>
          );
        }}
        ListEmptyComponent={
          <View style={styles.empty}>
            {syncing ? (
              <>
                <ActivityIndicator color="#2f6fed" />
                <Text style={styles.emptyHint}>{t("连接中…")}</Text>
              </>
            ) : !connectedNow ? (
              <>
                <Text style={styles.emptyTitle}>{t("未连接电脑")}</Text>
                <Text style={styles.emptyHint}>{t("在设置中连接电脑，即可同步会话与 Agent。")}</Text>
                <Pressable style={styles.button} onPress={() => router.push("/settings")}>
                  <Text style={styles.buttonText}>{t("在设置中连接")}</Text>
                </Pressable>
              </>
            ) : needle ? (
              <Text style={styles.emptyHint}>{t("没有匹配的会话")}</Text>
            ) : sessions.length > 0 && !showAll ? (
              <>
                <Text style={styles.emptyTitle}>{t("最近三天没有会话")}</Text>
                <Pressable style={styles.button} onPress={() => setShowAll(true)}>
                  <Text style={styles.buttonText}>{t("显示全部")}</Text>
                </Pressable>
              </>
            ) : (
              <>
                <Text style={styles.emptyTitle}>{t("开始一个会话")}</Text>
                <Text style={styles.emptyHint}>{t("可选用本机 BYOK 模型，或连接桌面端检测到的 ACP Agent。")}</Text>
                <Pressable style={styles.button} onPress={() => setPicker(true)}>
                  <Text style={styles.buttonText}>{t("新建会话")}</Text>
                </Pressable>
              </>
            )}
          </View>
        }
        ListFooterComponent={!needle && !showAll && sessions.length > visibleSessions.length ? (
          <Pressable style={styles.showMore} onPress={() => setShowAll(true)}>
            <Text style={styles.showMoreText}>{t("显示更早的会话")}</Text>
          </Pressable>
        ) : null}
      />

      <View style={styles.taskBar}>
        <TextInput
          style={styles.taskInput}
          value={draft}
          onChangeText={setDraft}
          placeholder={t("描述任务…")}
          placeholderTextColor="#666"
          multiline
        />
        <Pressable
          style={[styles.taskSend, !connectedNow && styles.taskSendDisabled]}
          onPress={() => {
            if (!connectedNow) {
              router.push("/settings");
              return;
            }
            setPicker(true);
          }}
        >
          <Text style={styles.taskSendText}>↑</Text>
        </Pressable>
      </View>

      <SessionAgentPicker
        visible={picker}
        onClose={() => setPicker(false)}
        onSelect={(agent) => void startSession(agent)}
      />
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414", padding: 20, paddingTop: 56 },
  header: { flexDirection: "row", alignItems: "center", gap: 12, marginBottom: 14 },
  avatar: { width: 38, height: 38, borderRadius: 19, overflow: "hidden", backgroundColor: "#1e1e1e" },
  avatarImage: { width: 38, height: 38 },
  headerTitles: { flex: 1 },
  headerTitle: { color: "#fff", fontSize: 17, fontWeight: "600" },
  headerMeta: { color: "#777", fontSize: 11, marginTop: 2 },
  plus: { color: "#fff", fontSize: 26, lineHeight: 28 },
  searchIcon: { width: 21, height: 21 },
  searchRing: {
    position: "absolute",
    left: 1,
    top: 1,
    width: 13,
    height: 13,
    borderRadius: 7,
    borderWidth: 1.5,
    borderColor: "#ddd",
  },
  searchHandle: {
    position: "absolute",
    right: 1,
    bottom: 2,
    width: 8,
    height: 1.5,
    backgroundColor: "#ddd",
    transform: [{ rotate: "45deg" }],
  },
  searchInput: {
    backgroundColor: "#1e1e1e",
    borderRadius: 10,
    paddingHorizontal: 12,
    paddingVertical: 10,
    color: "#fff",
    marginBottom: 10,
  },
  listBody: { flex: 1 },
  list: { paddingBottom: 24 },
  taskBar: { flexDirection: "row", alignItems: "flex-end", gap: 10, paddingTop: 10, paddingBottom: 18 },
  taskInput: {
    flex: 1,
    minHeight: 44,
    maxHeight: 120,
    backgroundColor: "#1e1e1e",
    borderRadius: 14,
    paddingHorizontal: 14,
    paddingTop: 12,
    paddingBottom: 12,
    color: "#fff",
    fontSize: 15,
  },
  taskSend: {
    width: 44,
    height: 44,
    borderRadius: 22,
    backgroundColor: "#2f6fed",
    alignItems: "center",
    justifyContent: "center",
  },
  taskSendDisabled: { backgroundColor: "#333" },
  taskSendText: { color: "#fff", fontSize: 20, fontWeight: "700" },
  liveSection: { marginBottom: 4, paddingBottom: 4 },
  liveBadge: { width: 26, height: 26, borderRadius: 7, backgroundColor: "#17351f", alignItems: "center", justifyContent: "center" },
  liveDot: { width: 8, height: 8, borderRadius: 4, backgroundColor: "#3fb950" },
  liveRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingVertical: 11,
    paddingLeft: 4,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  liveRowDot: { width: 7, height: 7, borderRadius: 4, backgroundColor: "#3fb950" },
  liveTitle: { color: "#fff", fontSize: 14, fontWeight: "600" },
  liveMeta: { color: "#777", fontSize: 11, marginTop: 3 },
  liveLoading: { paddingVertical: 14 },
  liveError: { color: "#ff6b6b", fontSize: 12, lineHeight: 17, paddingVertical: 6 },
  liveEmpty: { color: "#666", fontSize: 12, paddingVertical: 8 },
  groupHeader: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingTop: 18,
    paddingBottom: 6,
  },
  groupBadge: { width: 26, height: 26, borderRadius: 7 },
  groupLabel: { color: "#fff", fontSize: 14, fontWeight: "700", flexShrink: 1 },
  groupCategory: { color: "#555", fontSize: 10 },
  groupCount: { color: "#666", fontSize: 12 },
  groupAction: { color: "#2f6fed", fontSize: 12, marginLeft: "auto" },
  sessionRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: 10,
    paddingVertical: 12,
    paddingLeft: 4,
    borderBottomWidth: StyleSheet.hairlineWidth,
    borderBottomColor: "#2a2a2a",
  },
  badge: { width: 32, height: 32, borderRadius: 8, alignItems: "center", justifyContent: "center" },
  badgeText: { color: "#fff", fontSize: 11, fontWeight: "700" },
  sessionText: { flex: 1, minWidth: 0 },
  sessionTitle: { color: "#fff", fontSize: 15, fontWeight: "600" },
  sessionMeta: { color: "#777", fontSize: 12, marginTop: 4 },
  showMore: { alignItems: "center", paddingVertical: 16 },
  showMoreText: { color: "#2f6fed", fontSize: 13 },
  empty: { paddingTop: 80, alignItems: "center", gap: 10 },
  emptyTitle: { color: "#fff", fontSize: 20, fontWeight: "700" },
  emptyHint: { color: "#888", fontSize: 13, textAlign: "center", lineHeight: 19, marginBottom: 12 },
  button: { backgroundColor: "#2f6fed", borderRadius: 10, paddingVertical: 14, paddingHorizontal: 28, alignItems: "center" },
  buttonText: { color: "#fff", fontSize: 16, fontWeight: "600" },
});
