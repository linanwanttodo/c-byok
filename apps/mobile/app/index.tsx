// 连接入口：已配对时直接重连并进入模型页；否则扫码或手动输入配对。
import { useEffect, useRef, useState } from "react";
import { ActivityIndicator, Pressable, StyleSheet, Text, TextInput, View } from "react-native";
import { router } from "expo-router";
import { connect, request } from "../lib/gateway";
import { buildPairingUrl, loadPairing, savePairing, type Pairing } from "../lib/pairing";
import { useT } from "../lib/i18n";

export default function ConnectScreen() {
  const t = useT();
  const [checking, setChecking] = useState(true);
  const [saved, setSaved] = useState<Pairing | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manual, setManual] = useState(false);
  const [host, setHost] = useState("");
  const [token, setToken] = useState("");
  const alive = useRef(true);

  const connectWith = async (pairing: Pairing) => {
    setBusy(true);
    setError(null);
    try {
      await connect(buildPairingUrl(pairing));
      await request("ping");
      await savePairing(pairing);
      if (!alive.current) return;
      router.replace("/models");
    } catch (cause) {
      if (!alive.current) return;
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  useEffect(() => {
    alive.current = true;
    void (async () => {
      const stored = await loadPairing();
      if (!alive.current) return;
      setSaved(stored);
      setChecking(false);
      if (stored) await connectWith(stored);
    })();
    return () => {
      alive.current = false;
    };
  }, []);

  const connectManual = () => {
    const trimmedHost = host.trim();
    const trimmedToken = token.trim();
    if (!trimmedHost || !trimmedToken) {
      setError(t("请填写主机地址与配对码"));
      return;
    }
    void connectWith({ host: trimmedHost, token: trimmedToken });
  };

  return (
    <View style={styles.root}>
      <Text style={styles.name}>Grok Build</Text>
      <Text style={styles.subtitle}>
        {saved ? t("上次连接 {host}", { host: saved.host }) : t("连接到电脑上的 BYOK 服务")}
      </Text>

      {checking ? (
        <ActivityIndicator color="#2f6fed" />
      ) : (
        <>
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
                keyboardType="numbers-and-punctuation"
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
              <Pressable
                style={[styles.button, busy && styles.disabled]}
                onPress={connectManual}
                disabled={busy}
              >
                {busy ? <ActivityIndicator color="#fff" /> : <Text style={styles.buttonText}>{t("连接")}</Text>}
              </Pressable>
            </>
          )}

          {error && <Text style={styles.error}>{t(error)}</Text>}
          <Text style={styles.hint}>
            {t("在桌面端侧边栏打开「移动端」页扫码。扫一次后手机会记住这台电脑，下次自动连接。")}
          </Text>
        </>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1, backgroundColor: "#141414", padding: 24, justifyContent: "center", gap: 14 },
  name: { color: "#fff", fontSize: 32, fontWeight: "700", textAlign: "center" },
  subtitle: { color: "#999", fontSize: 14, textAlign: "center", marginBottom: 16 },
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
  secondary: { backgroundColor: "#1e1e1e", borderColor: "#2f6fed", borderWidth: 1 },
  disabled: { opacity: 0.5 },
  buttonText: { color: "#fff", fontSize: 16, fontWeight: "600" },
  secondaryText: { color: "#2f6fed", fontSize: 16, fontWeight: "600" },
  link: { color: "#2f6fed", fontSize: 13, textAlign: "center" },
  error: { color: "#ff6b6b", fontSize: 13 },
  hint: { color: "#666", fontSize: 12, textAlign: "center", lineHeight: 18 },
});
