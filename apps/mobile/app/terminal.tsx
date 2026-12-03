// 终端：在桌面端开 PTY，手机负责显示与输入。
import { useCallback, useEffect, useRef, useState } from "react";
import {
  ActivityIndicator,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  TextInput,
  View,
  useWindowDimensions,
} from "react-native";
import { router } from "expo-router";
import { applyTerminalOutput, openTerminal, type TerminalHandle } from "../lib/terminal";
import { useT } from "../lib/i18n";

const KEYS: { label: string; send: string }[] = [
  { label: "Ctrl+C", send: "\u0003" },
  { label: "Ctrl+D", send: "\u0004" },
  { label: "Tab", send: "\t" },
  { label: "Esc", send: "\u001b" },
  { label: "Up", send: "\u001b[A" },
  { label: "Down", send: "\u001b[B" },
];

export default function TerminalScreen() {
  const t = useT();
  const { width } = useWindowDimensions();
  const cols = Math.max(20, Math.floor((width - 24) / 8.4));
  const [screen, setScreen] = useState("");
  const [line, setLine] = useState("");
  const [status, setStatus] = useState<"open" | "exited" | "error">("open");
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const handle = useRef<TerminalHandle | null>(null);
  const scroll = useRef<ScrollView | null>(null);

  const append = useCallback((text: string) => {
    setScreen((current) => applyTerminalOutput(current, text));
  }, []);

  useEffect(() => {
    let alive = true;
    const initialCols = Math.max(20, Math.floor((width - 24) / 8.4));
    void (async () => {
      try {
        const opened = await openTerminal(initialCols, 40, {
          onOutput: (text) => {
            if (alive) append(text);
          },
          onExit: () => {
            if (alive) setStatus("exited");
          },
        });
        if (!alive) {
          opened.close();
          return;
        }
        handle.current = opened;
      } catch (cause) {
        if (!alive) return;
        setStatus("error");
        setError(cause instanceof Error ? cause.message : String(cause));
      }
    })();
    return () => {
      alive = false;
      handle.current?.close();
      handle.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [append, attempt]);

  useEffect(() => {
    handle.current?.resize(cols, 40);
  }, [cols]);

  const submit = () => {
    handle.current?.write(`${line}\r`);
    setLine("");
  };

  return (
    <View style={styles.root}>
      <View style={styles.header}>
        <Pressable onPress={() => router.replace("/")} hitSlop={10}>
          <Text style={styles.back}>{t("返回")}</Text>
        </Pressable>
        <Text style={styles.title}>{t("终端")}</Text>
        <Text style={styles.host}>{t("电脑")}</Text>
      </View>

      <ScrollView
        ref={scroll}
        style={styles.screen}
        contentContainerStyle={styles.screenContent}
        onContentSizeChange={() => scroll.current?.scrollToEnd({ animated: false })}
      >
        {status === "open" && !screen ? (
          <View style={styles.loading}>
            <ActivityIndicator color="#2f6fed" />
          </View>
        ) : (
          <Text style={styles.output} selectable>{screen}</Text>
        )}
        {status === "exited" && (
          <View style={styles.exitedRow}>
            <Text style={styles.exited}>{t("终端已结束")}</Text>
            <Pressable
              onPress={() => {
                setScreen("");
                setError(null);
                setStatus("open");
                setAttempt((value) => value + 1);
              }}
            >
              <Text style={styles.relink}>{t("重新连接")}</Text>
            </Pressable>
          </View>
        )}
        {error && <Text style={styles.error}>{t(error)}</Text>}
      </ScrollView>

      <ScrollView horizontal style={styles.keys} keyboardShouldPersistTaps="handled">
        {KEYS.map((key) => (
          <Pressable
            key={key.label}
            style={styles.key}
            onPress={() => handle.current?.write(key.send)}
            disabled={status !== "open"}
          >
            <Text style={styles.keyText}>{key.label}</Text>
          </Pressable>
        ))}
      </ScrollView>

      <View style={styles.composer}>
        <TextInput
          style={styles.input}
          value={line}
          onChangeText={setLine}
          onSubmitEditing={submit}
          placeholder={t("输入命令…")}
          placeholderTextColor="#555"
          autoCapitalize="none"
          autoCorrect={false}
          editable={status === "open"}
          returnKeyType="send"
          blurOnSubmit={false}
        />
        <Pressable style={styles.send} onPress={submit} disabled={status !== "open"}>
          <Text style={styles.sendText}>{t("运行")}</Text>
        </Pressable>
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#0b0b0b" },
  header: {
    flexDirection: "row",
    alignItems: "center",
    paddingHorizontal: 16,
    paddingTop: 52,
    paddingBottom: 10,
  },
  back: { color: "#2f6fed", fontSize: 15, width: 56 },
  title: { flex: 1, color: "#fff", fontSize: 15, fontWeight: "600", textAlign: "center" },
  host: { color: "#666", fontSize: 11, width: 56, textAlign: "right" },
  screen: { flex: 1, backgroundColor: "#0b0b0b" },
  screenContent: { padding: 12 },
  loading: { paddingTop: 40, alignItems: "center" },
  output: { color: "#d8d8d8", fontFamily: "monospace", fontSize: 12, lineHeight: 16 },
  exited: { color: "#888", fontSize: 12, marginTop: 8 },
  exitedRow: { flexDirection: "row", alignItems: "center", gap: 12, marginTop: 8 },
  relink: { color: "#2f6fed", fontSize: 12 },
  error: { color: "#ff6b6b", fontSize: 12, marginTop: 8 },
  keys: { maxHeight: 44, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: "#222" },
  key: { paddingHorizontal: 12, paddingVertical: 10 },
  keyText: { color: "#bbb", fontSize: 12, fontFamily: "monospace" },
  composer: {
    flexDirection: "row",
    gap: 8,
    padding: 10,
    paddingBottom: 26,
    borderTopWidth: StyleSheet.hairlineWidth,
    borderTopColor: "#222",
  },
  input: {
    flex: 1,
    backgroundColor: "#141414",
    borderRadius: 8,
    paddingHorizontal: 12,
    paddingVertical: 10,
    color: "#eee",
    fontSize: 13,
    fontFamily: "monospace",
  },
  send: { backgroundColor: "#2f6fed", borderRadius: 8, paddingHorizontal: 14, justifyContent: "center" },
  sendText: { color: "#fff", fontSize: 13, fontWeight: "600" },
});
