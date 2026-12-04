// 桌面 Grok 实时会话：订阅一个 conversationId，显示订阅后的增量消息。
import { useCallback, useRef, useState } from "react";
import {
  ActivityIndicator,
  FlatList,
  KeyboardAvoidingView,
  Platform,
  Pressable,
  StyleSheet,
  Text,
  TextInput,
  View,
} from "react-native";
import { router, useFocusEffect, useLocalSearchParams } from "expo-router";
import {
  grokSend,
  grokSubscribe,
  grokUnsubscribe,
  onEvent,
  type GrokLiveUpdate,
} from "../lib/gateway";
import { syncSessions, type Session } from "../lib/sessions";
import { useT } from "../lib/i18n";

type LiveRole = "user" | "assistant" | "thinking" | "tool" | "notice";

interface LiveMessage {
  id: string;
  role: LiveRole;
  text: string;
  callId?: string;
  name?: string;
  phase?: string;
}

function matchingSession(sessions: Session[], conversationId: string): Session | undefined {
  return sessions.find((session) => (
    session.id === conversationId
    || session.id === `grok:${conversationId}`
    || session.id.endsWith(`:${conversationId}`)
  ));
}

export default function LiveScreen() {
  const t = useT();
  const params = useLocalSearchParams<{ conversationId?: string; title?: string }>();
  const conversationId = typeof params.conversationId === "string" ? params.conversationId : "";
  const routeTitle = typeof params.title === "string" ? params.title : "";
  const [title, setTitle] = useState(routeTitle);
  const [messages, setMessages] = useState<LiveMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [subscribed, setSubscribed] = useState(false);
  const [runStatus, setRunStatus] = useState<"unknown" | "active" | "ended">("unknown");
  const [error, setError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const nextId = useRef(0);
  const sendingRef = useRef(false);
  const listRef = useRef<FlatList<LiveMessage> | null>(null);

  useFocusEffect(
    useCallback(() => {
      if (!conversationId) {
        setError("缺少 conversationId");
        return;
      }
      let alive = true;
      nextId.current = 0;
      setTitle(routeTitle);
      setMessages([]);
      setDraft("");
      setError(null);
      setSubscribed(false);
      setRunStatus("unknown");
      setSending(false);
      sendingRef.current = false;

      const appendDelta = (role: "assistant" | "thinking", text: string) => {
        if (!text) return;
        setMessages((current) => {
          const last = current[current.length - 1];
          if (last?.role === role) {
            const next = [...current];
            next[next.length - 1] = { ...last, text: last.text + text };
            return next;
          }
          nextId.current += 1;
          return [...current, { id: `${role}-${nextId.current}`, role, text }];
        });
      };

      const off = onEvent((reply) => {
        if (reply.type !== "grok_update") return;
        const update = reply.data as GrokLiveUpdate | undefined;
        if (!update || update.conversationId !== conversationId) return;
        switch (update.kind) {
          case "assistant_delta":
            appendDelta("assistant", update.text ?? "");
            return;
          case "thinking_delta":
            appendDelta("thinking", update.text ?? "");
            return;
          case "user_message": {
            const text = update.text ?? "";
            if (!text) return;
            const id = update.messageId ? `user-${update.messageId}` : `user-live-${(nextId.current += 1)}`;
            setMessages((current) => {
              const index = current.findIndex((message) => message.id === id);
              if (index >= 0) {
                const next = [...current];
                next[index] = { ...next[index], role: "user", text };
                return next;
              }
              return [...current, { id, role: "user", text }];
            });
            return;
          }
          case "tool_call": {
            const callId = update.callId ?? "";
            if (!callId) return;
            setMessages((current) => {
              const index = current.findIndex((message) => message.role === "tool" && message.callId === callId);
              if (index >= 0) {
                const next = [...current];
                next[index] = {
                  ...next[index],
                  name: update.name ?? next[index].name,
                  phase: update.phase ?? next[index].phase,
                };
                return next;
              }
              return [...current, {
                id: `tool-${callId}`,
                role: "tool",
                text: "",
                callId,
                name: update.name ?? "",
                phase: update.phase ?? "",
              }];
            });
            return;
          }
          case "run_status":
            if (update.status === "active" || update.status === "ended") setRunStatus(update.status);
            return;
          default:
            return;
        }
      });

      void (async () => {
        try {
          const sync = await syncSessions();
          if (!alive) return;
          const found = matchingSession(sync.sessions, conversationId);
          if (found?.title) setTitle(found.title);
          const seed: LiveMessage[] = found
            ? found.messages
              .filter((message) => message.role === "user" || message.role === "assistant")
              .map((message, index) => ({
                id: `seed-${index}`,
                role: message.role,
                text: message.content,
              }))
            : [];
          setMessages([
            ...seed,
            { id: "live-notice", role: "notice", text: t("仅显示订阅后的实时消息") },
          ]);
        } catch (cause) {
          if (alive) setError(cause instanceof Error ? cause.message : String(cause));
        }
        try {
          await grokSubscribe(conversationId);
          if (!alive) {
            void grokUnsubscribe(conversationId).catch(() => undefined);
            return;
          }
          setSubscribed(true);
        } catch (cause) {
          if (alive) setError(cause instanceof Error ? cause.message : String(cause));
        }
      })();

      return () => {
        alive = false;
        off();
        void grokUnsubscribe(conversationId).catch(() => undefined);
      };
    }, [conversationId, routeTitle, t]),
  );

  const statusText = runStatus === "ended"
    ? t("已结束")
    : runStatus === "active" && subscribed
      ? t("运行中")
      : !subscribed && error
        ? t("实时会话未连接")
        : t("正在连接实时会话…");
  const statusColor = runStatus === "ended"
    ? "#888"
    : runStatus === "active" && subscribed
      ? "#3fb950"
      : "#d29922";
  const canSend = subscribed && runStatus === "active" && !sending;
  const phaseText = (phase: string | undefined): string => {
    if (phase === "started") return t("开始");
    if (phase === "completed") return t("完成");
    return phase ?? "";
  };

  const send = async () => {
    const text = draft.trim();
    if (!text || !canSend || sendingRef.current) return;
    sendingRef.current = true;
    setSending(true);
    setError(null);
    try {
      const messageId = await grokSend(conversationId, text);
      setDraft("");
      setMessages((current) => {
        const id = `user-${messageId}`;
        if (current.some((message) => message.id === id)) return current;
        return [...current, { id, role: "user", text }];
      });
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      sendingRef.current = false;
      setSending(false);
    }
  };

  return (
    <KeyboardAvoidingView
      style={styles.root}
      behavior={Platform.OS === "ios" ? "padding" : undefined}
    >
      <View style={styles.header}>
        <Pressable onPress={() => router.replace("/")} hitSlop={10}>
          <Text style={styles.back}>{t("返回")}</Text>
        </Pressable>
        <View style={styles.headerCenter}>
          <Text style={styles.title} numberOfLines={1}>{title || t("桌面实时会话")}</Text>
          <View style={styles.statusRow}>
            <View style={[styles.statusDot, { backgroundColor: statusColor }]} />
            <Text style={styles.statusText}>{statusText}</Text>
          </View>
        </View>
        <View style={styles.headerSpacer} />
      </View>

      <FlatList
        ref={listRef}
        data={messages}
        keyExtractor={(message) => message.id}
        contentContainerStyle={styles.list}
        onContentSizeChange={() => listRef.current?.scrollToEnd({ animated: true })}
        renderItem={({ item }) => {
          if (item.role === "notice") {
            return <Text style={styles.notice}>{item.text}</Text>;
          }
          if (item.role === "tool") {
            return (
              <View style={styles.toolRow}>
                <View style={styles.toolBar} />
                <Text style={styles.toolText} numberOfLines={2}>
                  {t("工具调用")} · {item.name || item.callId || ""} · {phaseText(item.phase)}
                </Text>
              </View>
            );
          }
          const thinking = item.role === "thinking";
          return (
            <View style={[
              styles.bubble,
              item.role === "user" ? styles.userBubble : styles.assistantBubble,
              thinking && styles.thinkingBubble,
            ]}>
              <Text style={[styles.bubbleText, thinking && styles.thinkingText]}>{item.text}</Text>
            </View>
          );
        }}
        ListEmptyComponent={
          <View style={styles.loading}>
            <ActivityIndicator color="#2f6fed" />
          </View>
        }
      />

      {error && <Text style={styles.error}>{error}</Text>}
      {runStatus === "ended" && (
        <View style={styles.ended}>
          <Text style={styles.endedText}>{t("实时会话已结束，无法继续发送。")}</Text>
        </View>
      )}

      <View style={styles.composer}>
        <TextInput
          style={styles.input}
          value={draft}
          onChangeText={setDraft}
          placeholder={runStatus === "ended" ? t("实时会话已结束") : t("发送实时消息…")}
          placeholderTextColor="#666"
          multiline
          editable={subscribed && runStatus !== "ended"}
        />
        <View style={styles.composerRow}>
          <Text style={styles.statusText} numberOfLines={1}>{statusText}</Text>
          <View style={styles.composerSpacer} />
          <Pressable
            style={[styles.send, (!canSend || !draft.trim()) && styles.sendDisabled]}
            onPress={() => void send()}
            disabled={!canSend || !draft.trim()}
          >
            {sending ? (
              <ActivityIndicator size="small" color="#fff" />
            ) : (
              <Text style={styles.sendText}>{t("发送")}</Text>
            )}
          </Pressable>
        </View>
      </View>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414" },
  header: { flexDirection: "row", alignItems: "center", paddingHorizontal: 16, paddingTop: 52, paddingBottom: 12, gap: 12 },
  back: { color: "#2f6fed", fontSize: 15, width: 44 },
  headerCenter: { flex: 1, alignItems: "center" },
  headerSpacer: { width: 44 },
  title: { color: "#fff", fontSize: 15, fontWeight: "600" },
  statusRow: { flexDirection: "row", alignItems: "center", gap: 5, marginTop: 2 },
  statusDot: { width: 6, height: 6, borderRadius: 3 },
  statusText: { color: "#777", fontSize: 11 },
  list: { padding: 16, gap: 10, paddingBottom: 20 },
  bubble: { maxWidth: "86%", borderRadius: 12, paddingHorizontal: 14, paddingVertical: 10 },
  userBubble: { alignSelf: "flex-end", backgroundColor: "#2f6fed" },
  assistantBubble: { alignSelf: "flex-start", backgroundColor: "#1e1e1e" },
  thinkingBubble: { backgroundColor: "#171717", borderWidth: StyleSheet.hairlineWidth, borderColor: "#2a2a2a" },
  bubbleText: { color: "#f2f2f2", fontSize: 15, lineHeight: 21 },
  thinkingText: { color: "#888", fontSize: 13, lineHeight: 19, fontStyle: "italic" },
  notice: { color: "#777", fontSize: 11, textAlign: "center", paddingVertical: 8, lineHeight: 16 },
  toolRow: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    alignSelf: "flex-start",
    maxWidth: "90%",
    paddingVertical: 4,
  },
  toolBar: { width: 3, height: 18, borderRadius: 2, backgroundColor: "#2f6fed" },
  toolText: { color: "#aaa", fontSize: 12, flexShrink: 1 },
  loading: { paddingTop: 60, alignItems: "center" },
  error: { color: "#ff6b6b", fontSize: 12, paddingHorizontal: 16, paddingBottom: 6 },
  ended: { marginHorizontal: 12, padding: 10, borderRadius: 10, backgroundColor: "#1a1a1a" },
  endedText: { color: "#999", fontSize: 12, textAlign: "center" },
  composer: {
    gap: 8,
    margin: 12,
    marginBottom: 28,
    padding: 12,
    backgroundColor: "#1e1e1e",
    borderRadius: 16,
  },
  input: { minHeight: 40, maxHeight: 140, padding: 0, color: "#fff", fontSize: 15 },
  composerRow: { flexDirection: "row", alignItems: "center", gap: 10 },
  composerSpacer: { flex: 1 },
  send: {
    minWidth: 54,
    height: 34,
    borderRadius: 17,
    paddingHorizontal: 14,
    backgroundColor: "#2f6fed",
    alignItems: "center",
    justifyContent: "center",
  },
  sendDisabled: { opacity: 0.4 },
  sendText: { color: "#fff", fontSize: 12, fontWeight: "600" },
});
