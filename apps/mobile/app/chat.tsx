// 会话页：实时流式输出；一个会话绑定一个 Agent（BYOK 模型或 ACP Agent）。
import { useCallback, useEffect, useRef, useState } from "react";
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
import { router, useLocalSearchParams } from "expo-router";
import { onEvent, request, streamChat } from "../lib/gateway";
import { loadSessions, saveSession, sessionTitle, type Session } from "../lib/sessions";
import { useT } from "../lib/i18n";

interface Message {
  role: "user" | "assistant";
  content: string;
}

export default function ChatScreen() {
  const t = useT();
  const params = useLocalSearchParams<{ id: string }>();
  const [session, setSession] = useState<Session | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [draft, setDraft] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const cancelRef = useRef<(() => void) | null>(null);
  const acpSessionRef = useRef<string | null>(null);
  const activeAcpAgent = useRef<string | null>(null);
  const acpCwd = useRef<string | null>(null);
  const assistantRef = useRef("");
  const alive = useRef(true);

  const persist = useCallback(
    async (next: Message[]) => {
      if (!session) return;
      const updated: Session = {
        ...session,
        messages: next,
        title: sessionTitle(next),
        updatedAt: Date.now(),
      };
      setSession(updated);
      setMessages(next);
      await saveSession(updated);
    },
    [session],
  );

  useEffect(() => {
    alive.current = true;
    void (async () => {
      const sessions = await loadSessions();
      const found = sessions.find((item) => item.id === params.id);
      if (!found) {
        router.replace("/");
        return;
      }
      setSession(found);
      setMessages(found.messages);
    })();
    return () => {
      alive.current = false;
      cancelRef.current?.();
    };
  }, [params.id]);

  useEffect(() => {
    if (!session || session.agent?.kind !== "acp") return;
    return onEvent((reply) => {
      if (reply.type !== "acp_update") return;
      const update = (reply.data as any)?.params?.update;
      if (update?.sessionUpdate !== "agent_message_chunk") return;
      const text = update.content?.type === "text" ? String(update.content.text ?? "") : "";
      if (!text) return;
      assistantRef.current += text;
      setMessages((current) => {
        const next = [...current];
        const last = next[next.length - 1];
        if (last?.role === "assistant") {
          next[next.length - 1] = { ...last, content: assistantRef.current };
        }
        return next;
      });
    });
  }, [session?.agent?.kind, session?.id]);

  const finish = useCallback(
    async (text: string, base: Message[]) => {
      const next = [...base, { role: "assistant" as const, content: text }];
      await persist(next);
      if (alive.current) setStreaming(false);
    },
    [persist],
  );

  const send = async () => {
    const text = draft.trim();
    if (!text || streaming || !session?.agent) return;
    const nextMessages: Message[] = [...messages, { role: "user", content: text }];
    setDraft("");
    setError(null);
    setStreaming(true);
    setMessages(nextMessages);
    await persist(nextMessages);
    if (session.agent.kind === "byok") {
      assistantRef.current = "";
      const cancel = streamChat(
        session.agent.model,
        nextMessages,
        {
          onDelta: (delta) => {
            assistantRef.current += delta;
            setMessages((current) => {
              const next = [...current];
              const last = next[next.length - 1];
              if (last?.role === "assistant") {
                next[next.length - 1] = { ...last, content: assistantRef.current };
              } else {
                next.push({ role: "assistant", content: assistantRef.current });
              }
              return next;
            });
          },
          onDone: () => void finish(assistantRef.current, nextMessages),
          onError: (message) => {
            setError(message);
            setStreaming(false);
          },
        },
      );
      cancelRef.current = cancel;
      return;
    }

    try {
      // 一个会话只绑定一个 Agent：切换会话时重启桌面宿主，避免沿用上一个 Agent。
      if (activeAcpAgent.current !== session.agent.id) {
        await request("acp_stop").catch(() => undefined);
        await request("acp_select", { id: session.agent.id });
        await request("acp_start");
        activeAcpAgent.current = session.agent.id;
        acpSessionRef.current = null;
      }
      if (!acpSessionRef.current) {
        if (!acpCwd.current) {
          const info = (await request("desktop_info")) as { home?: string };
          acpCwd.current = info?.home ?? "/";
        }
        const started = (await request("acp_request", {
          method: "session/new",
          params: { cwd: acpCwd.current, mcpServers: [] },
        })) as { sessionId?: string };
        acpSessionRef.current = started?.sessionId ?? null;
      }
      assistantRef.current = "";
      setMessages((current) => [...current, { role: "assistant", content: "" }]);
      const sessionId = acpSessionRef.current;
      if (!sessionId) throw new Error(t("Agent 没有返回会话 ID"));
      await request("acp_request", {
        method: "session/prompt",
        params: { sessionId, prompt: [{ type: "text", text }] },
      });
      await finish(assistantRef.current, nextMessages);
    } catch (cause) {
      activeAcpAgent.current = null;
      acpSessionRef.current = null;
      setError(cause instanceof Error ? cause.message : String(cause));
      setStreaming(false);
    }
  };

  const stop = async () => {
    if (session?.agent?.kind === "acp" && acpSessionRef.current) {
      await request("acp_request", {
        method: "session/cancel",
        params: { sessionId: acpSessionRef.current },
      }).catch(() => undefined);
    }
    cancelRef.current?.();
    setStreaming(false);
  };

  if (!session) {
    return (
      <View style={styles.centered}>
        <ActivityIndicator color="#2f6fed" />
      </View>
    );
  }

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
          <Text style={styles.title} numberOfLines={1}>{session.title}</Text>
          <Text style={styles.agent} numberOfLines={1}>{session.agent?.label ?? t("未选择 Agent")}</Text>
        </View>
        <View style={styles.headerSpacer} />
      </View>

      <FlatList
        data={messages}
        keyExtractor={(_, index) => String(index)}
        contentContainerStyle={styles.list}
        renderItem={({ item }) => (
          <View style={[styles.bubble, item.role === "user" ? styles.userBubble : styles.assistantBubble]}>
            <Text style={styles.bubbleText}>{item.content}</Text>
          </View>
        )}
        ListEmptyComponent={
          <Text style={styles.emptyHint}>{t("发送一条消息开始对话，回复会实时显示。")}</Text>
        }
      />

      {error && <Text style={styles.error}>{t(error)}</Text>}
      <View style={styles.composer}>
        <TextInput
          style={styles.input}
          value={draft}
          onChangeText={setDraft}
          placeholder={t("发消息…")}
          placeholderTextColor="#666"
          multiline
        />
        <Pressable
          style={[styles.send, streaming && styles.stop]}
          onPress={() => (streaming ? void stop() : void send())}
          disabled={!streaming && !draft.trim()}
        >
          {streaming ? (
            <Text style={styles.sendText}>{t("停止")}</Text>
          ) : (
            <Text style={styles.sendText}>{t("发送")}</Text>
          )}
        </Pressable>
      </View>
    </KeyboardAvoidingView>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414" },
  centered: { flex: 1, backgroundColor: "#141414", alignItems: "center", justifyContent: "center" },
  header: { flexDirection: "row", alignItems: "center", paddingHorizontal: 16, paddingTop: 52, paddingBottom: 12, gap: 12 },
  back: { color: "#2f6fed", fontSize: 15, width: 44 },
  headerCenter: { flex: 1, alignItems: "center" },
  headerSpacer: { width: 44 },
  title: { color: "#fff", fontSize: 15, fontWeight: "600" },
  agent: { color: "#777", fontSize: 11, marginTop: 2 },
  list: { padding: 16, gap: 10 },
  bubble: { maxWidth: "86%", borderRadius: 12, paddingHorizontal: 14, paddingVertical: 10 },
  userBubble: { alignSelf: "flex-end", backgroundColor: "#2f6fed" },
  assistantBubble: { alignSelf: "flex-start", backgroundColor: "#1e1e1e" },
  bubbleText: { color: "#f2f2f2", fontSize: 15, lineHeight: 21 },
  emptyHint: { color: "#666", fontSize: 13, textAlign: "center", marginTop: 40 },
  error: { color: "#ff6b6b", fontSize: 12, paddingHorizontal: 16, paddingBottom: 6 },
  composer: { flexDirection: "row", alignItems: "flex-end", gap: 10, padding: 12, paddingBottom: 28 },
  input: {
    flex: 1,
    maxHeight: 140,
    backgroundColor: "#1e1e1e",
    borderRadius: 12,
    paddingHorizontal: 14,
    paddingVertical: 10,
    color: "#fff",
    fontSize: 15,
  },
  send: { backgroundColor: "#2f6fed", borderRadius: 10, paddingHorizontal: 14, paddingVertical: 11 },
  stop: { backgroundColor: "#333" },
  sendText: { color: "#fff", fontSize: 14, fontWeight: "600" },
});
