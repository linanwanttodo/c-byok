// 连接向导：输入桌面端显示的主机地址与配对码（或直接粘贴扫码得到的链接）。
import { useState } from "react";
import { ActivityIndicator, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { router } from "expo-router";
import { buildPairingUrl, connected, connect, request } from "../lib/gateway";

export default function ConnectScreen() {
  const [host, setHost] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const connectNow = () => {
    const trimmedHost = host.trim();
    const trimmedToken = token.trim();
    if (!trimmedHost || !trimmedToken) {
      setError("请填写主机地址与配对码");
      return;
    }
    setBusy(true);
    setError(null);
    connect(
      buildPairingUrl(trimmedHost, trimmedToken),
      () => {
        request("models", (data, failure) => {
          setBusy(false);
          if (failure) {
            setError(failure);
            return;
          }
          router.push({ pathname: "/models", params: { host: trimmedHost, token: trimmedToken } });
        });
      },
      (cause) => {
        setBusy(false);
        setError(cause);
      },
    );
  };

  return (
    <View style={styles.root}>
      <Text style={styles.title}>Grok Build</Text>
      <Text style={styles.subtitle}>连接到电脑上的 BYOK 服务</Text>
      <TextInput
        style={styles.input}
        placeholder="主机地址，如 192.168.43.100:13294"
        placeholderTextColor="#666"
        autoCapitalize="none"
        autoCorrect={false}
        keyboardType="numbers-and-punctuation"
        value={host}
        onChangeText={setHost}
      />
      <TextInput
        style={[styles.input, styles.token]}
        placeholder="配对码（桌面端「移动端」页可见）"
        placeholderTextColor="#666"
        autoCapitalize="none"
        autoCorrect={false}
        value={token}
        onChangeText={setToken}
        multiline
      />
      <Pressable style={[styles.button, connected() && styles.connected]} onPress={connectNow} disabled={busy}>
        {busy ? <ActivityIndicator color="#fff" /> : <Text style={styles.buttonText}>连接</Text>}
      </Pressable>
      {error && <Text style={styles.error}>{error}</Text>}
      <Text style={styles.hint}>
        在桌面端侧边栏打开「移动端」页，扫描二维码或手动输入主机地址与配对码。
      </Text>
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414", padding: 24, justifyContent: "center", gap: 14 },
  title: { color: "#fff", fontSize: 32, fontWeight: "700", textAlign: "center" },
  subtitle: { color: "#999", fontSize: 14, textAlign: "center", marginBottom: 24 },
  input: {
    backgroundColor: "#1e1e1e",
    borderRadius: 10,
    paddingHorizontal: 14,
    paddingVertical: 12,
    color: "#fff",
    fontSize: 15,
  },
  token: { minHeight: 72, textAlignVertical: "top" },
  button: {
    backgroundColor: "#2f6fed",
    borderRadius: 10,
    paddingVertical: 14,
    alignItems: "center",
  },
  connected: { backgroundColor: "#1e9e62" },
  buttonText: { color: "#fff", fontSize: 16, fontWeight: "600" },
  error: { color: "#ff6b6b", fontSize: 13 },
  hint: { color: "#666", fontSize: 12, textAlign: "center", lineHeight: 18 },
});
